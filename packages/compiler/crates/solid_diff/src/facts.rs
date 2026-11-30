//! Fact-level comparison: every JSX classification question the legacy compiler asks while
//! compiling must get the same answer from `solid_semantic`, which computes its facts once on
//! the untouched tree; and so must every static value it reads at an identifier, from the
//! static-values fact computed for that mode's timing (the DOM learns a statement's bindings
//! after it, SSR before it).

use oxc_allocator::Allocator;
use oxc_ast::{AstKind, AstType};
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
use solid_kernel::Document;
use solid_legacy::{StaticAnswer, StaticLookup};
use solid_semantic::{CollectAt, Needs, Options, StaticValue, analyze};
use solidjs_compiler::TransformOptions;

use crate::{Input, InputKind, dom_renderer};

/// The modes whose classification questions are collected, with the static marker each uses.
fn modes() -> Vec<(&'static str, TransformOptions, &'static str)> {
    let mode = |generate: &str, hydratable: bool| TransformOptions {
        generate: Some(generate.into()),
        hydratable: Some(hydratable),
        ..Default::default()
    };
    vec![
        ("dom", mode("dom", false), "@static"),
        ("dom-hydratable", mode("dom", true), "@static"),
        ("ssr", mode("ssr", false), "@static"),
        ("ssr-hydratable", mode("ssr", true), "@static"),
        ("universal", mode("universal", false), "@static"),
        (
            "dynamic",
            TransformOptions {
                generate: Some("dynamic".into()),
                renderers: dom_renderer(&["div", "span", "a", "button", "p", "ul", "li", "svg"]),
                ..Default::default()
            },
            "@static",
        ),
        (
            "dom/static-marker",
            TransformOptions {
                static_marker: Some("@once".into()),
                ..Default::default()
            },
            "@once",
        ),
    ]
}

#[derive(Debug, Clone)]
pub struct Mismatch {
    pub mode: &'static str,
    pub input: String,
    pub span: (u32, u32),
    pub check_tags: bool,
    pub legacy: bool,
    pub new: Option<bool>,
    pub text: String,
    /// Node type legacy asked about, and the source node types at that span.
    pub kinds: (AstType, Vec<AstType>),
}

#[derive(Debug, Default)]
pub struct FactReport {
    pub inputs: usize,
    pub questions: usize,
    pub agreed: usize,
    /// Agreed only when the static marker is ignored (spread children skip it in legacy).
    pub agreed_without_marker: usize,
    pub disagreed: Vec<Mismatch>,
    /// Questions about a span the untouched tree has no node at.
    pub unanswered: Vec<Mismatch>,
    /// Questions about a node a rewrite produced before classification that the render plan
    /// answers (legacy's `lowerShow` turns `<Show>` into a ternary, fragments and `void 0` at
    /// the element's span): the answers agreed, and the disagreements.
    pub planned: usize,
    pub planned_disagreed: Vec<Mismatch>,
    /// Questions about other nodes a rewrite produced, which neither answers.
    pub rewritten: Vec<Mismatch>,
    /// Static values legacy read at an identifier, in the DOM and SSR modes.
    pub values: usize,
    pub values_agreed: usize,
    /// Of those, read in SSR, whose fact learns a statement's bindings before it.
    pub values_agreed_ssr: usize,
    /// The fact answered `Unknown`: the plan refuses the module.
    pub values_unknown: usize,
    pub values_disagreed: Vec<ValueMismatch>,
    /// Read at a source identifier the fact has no answer for.
    pub values_unanswered: Vec<ValueMismatch>,
    /// Read at an identifier legacy generated, which no source node is.
    pub values_generated: usize,
    /// The props objects SSR's `hoistProps` considered (inside a function, a component's), in
    /// the modules the rebuild compiles, hydratable or not: legacy's count, how many it hoisted, the moved temps.
    pub props: usize,
    pub props_hoisted: usize,
    pub props_temps: usize,
    pub props_agreed: usize,
    pub props_disagreed: Vec<PropsMismatch>,
    /// Considered by one side only.
    pub props_unanswered: Vec<PropsMismatch>,
    /// Modules with a considered object that the rebuild refuses.
    pub props_refused: usize,
    /// Objects legacy kept in modules where no component writes a getter, which the rebuild
    /// does not walk.
    pub props_unwalked: usize,
}

type PropsSite = ((u32, u32), Option<(Vec<String>, Vec<Vec<String>>)>);

#[derive(Debug, Clone)]
pub struct PropsMismatch {
    pub input: String,
    pub span: (u32, u32),
    pub legacy: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ValueMismatch {
    pub mode: &'static str,
    pub input: String,
    pub span: (u32, u32),
    pub legacy: String,
    pub new: String,
    pub text: String,
}

/// Node ids by span, outermost first.
struct SpanIndex(FxHashMap<(u32, u32), Vec<(NodeId, AstType)>>);

impl<'a> Visit<'a> for SpanIndex {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        let span = kind.span();
        self.0
            .entry((span.start, span.end))
            .or_default()
            .push((kind.node_id(), kind.ty()));
    }
}

pub fn compare_facts(inputs: &[Input], threads: usize) -> FactReport {
    let inputs: Vec<&Input> = inputs
        .iter()
        .filter(|input| input.kind == InputKind::Jsx)
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let reports: Vec<FactReport> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut report = FactReport::default();
                    let modes = modes();
                    loop {
                        let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(input) = inputs.get(index) else {
                            break;
                        };
                        compare_input(input, &modes, &mut report);
                        report.inputs += 1;
                    }
                    report
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().expect("worker panicked"))
            .collect()
    });
    let mut total = FactReport::default();
    for report in reports {
        total.inputs += report.inputs;
        total.questions += report.questions;
        total.agreed += report.agreed;
        total.agreed_without_marker += report.agreed_without_marker;
        total.disagreed.extend(report.disagreed);
        total.unanswered.extend(report.unanswered);
        total.planned += report.planned;
        total.planned_disagreed.extend(report.planned_disagreed);
        total.rewritten.extend(report.rewritten);
        total.values += report.values;
        total.values_agreed += report.values_agreed;
        total.values_agreed_ssr += report.values_agreed_ssr;
        total.values_unknown += report.values_unknown;
        total.values_disagreed.extend(report.values_disagreed);
        total.values_unanswered.extend(report.values_unanswered);
        total.values_generated += report.values_generated;
        total.props += report.props;
        total.props_hoisted += report.props_hoisted;
        total.props_temps += report.props_temps;
        total.props_agreed += report.props_agreed;
        total.props_disagreed.extend(report.props_disagreed);
        total.props_unanswered.extend(report.props_unanswered);
        total.props_refused += report.props_refused;
        total.props_unwalked += report.props_unwalked;
    }
    total
}

fn compare_input(
    input: &Input,
    modes: &[(&'static str, TransformOptions, &'static str)],
    report: &mut FactReport,
) {
    let allocator = Allocator::default();
    let document = Document::new(&input.source, &input.filename);
    let Ok(module) = solid_syntax::parse(&allocator, &document) else {
        return;
    };

    for (mode, options, marker) in modes {
        let built_ins = solid_compile::DEFAULT_BUILT_INS;
        let facts = analyze(
            &module,
            Needs::JSX | Needs::SHOW,
            &Options {
                static_marker: marker,
                built_ins: &built_ins,
                lower_show: Some("@solidjs/web"),
                ..Options::default()
            },
        );
        let jsx = facts.jsx();
        // Node ids are final only after analysis: semantic renumbers what the parser assigned.
        let mut index = SpanIndex(FxHashMap::default());
        index.visit_program(&module.program);
        let dom_elements = match *mode {
            "dom" | "dom-hydratable" | "dom/static-marker" => Some(None),
            "dynamic" => Some(options.renderers.as_ref().map(|renderers| {
                renderers
                    .iter()
                    .flat_map(|renderer| renderer.elements.clone())
                    .collect::<Vec<_>>()
            })),
            _ => None,
        };
        let mut planned = planned_answers(&module.program, &facts, dom_elements.as_ref());
        if dom_elements.is_some() || *mode == "universal" {
            folded_answers(&module, marker, *mode == "universal", &index, &mut planned);
        }
        let options = TransformOptions {
            filename: Some(input.filename.clone()),
            ..clone(options)
        };
        let (((_, decisions), lookups), props) = solid_legacy::capture_props_sites(|| {
            solid_legacy::capture_static_values(|| {
                solid_legacy::capture_classification(|| {
                    solidjs_compiler::legacy::transform(
                        input.source.clone(),
                        Some(clone_with_name(&options)),
                    )
                })
            })
        });
        if matches!(*mode, "ssr" | "ssr-hydratable") {
            compare_props(input, &options, props, report);
        }
        let collect_at = match *mode {
            "dom" | "dom-hydratable" | "dom/static-marker" | "universal" | "dynamic" => {
                Some(CollectAt::StatementEnd)
            }
            "ssr" | "ssr-hydratable" => Some(CollectAt::StatementStart),
            _ => None,
        };
        if let Some(collect_at) = collect_at {
            compare_values(
                input, mode, &module, marker, collect_at, &index, lookups, report,
            );
        }
        // The universal transform classifies a child hole's condition branches after lowering
        // their JSX: a node holding a fragment then holds its value instead (inventory §7),
        // which the plan answers for a fragment branch and refuses deeper.
        let lowered = if matches!(*mode, "universal" | "dynamic") {
            lowered_fragments(&module.program)
        } else {
            LoweredFragments::default()
        };
        for ((start, end, check_tags), legacy, kind) in decisions {
            report.questions += 1;
            let nodes = index.0.get(&(start, end));
            let rewritten = nodes.is_some_and(|nodes| nodes.iter().all(|(_, k)| *k != kind))
                || (check_tags && lowered.holds((start, end)))
                || (!check_tags && lowered.test_holds_element((start, end)));
            let answer = nodes.and_then(|nodes| nodes.iter().find_map(|(id, _)| jsx.get(*id)));
            let mismatch = |new| Mismatch {
                mode,
                input: input.path.display().to_string(),
                span: (start, end),
                check_tags,
                legacy,
                new,
                text: input
                    .source
                    .get(start as usize..end as usize)
                    .unwrap_or("")
                    .chars()
                    .take(120)
                    .collect(),
                kinds: (
                    kind,
                    nodes
                        .map(|n| n.iter().map(|(_, k)| *k).collect())
                        .unwrap_or_default(),
                ),
            };
            let plan: Vec<bool> = planned
                .get(&(start, end))
                .into_iter()
                .flatten()
                .filter(|(planned_kind, _)| *planned_kind == kind)
                .map(|(_, dynamic)| dynamic.is_dynamic(check_tags, true))
                .collect();
            // A style object the DOM splits is asked about with its static keys gone: a node
            // at the source object's span, which the plan answers.
            let split = kind == AstType::ObjectExpression && !plan.is_empty();
            match answer {
                _ if (rewritten || split) && !plan.is_empty() => {
                    if plan.contains(&legacy) {
                        report.planned += 1;
                    } else {
                        report
                            .planned_disagreed
                            .push(mismatch(plan.first().copied()));
                    }
                }
                _ if rewritten => report
                    .rewritten
                    .push(mismatch(answer.map(|f| f.is_dynamic(check_tags, true)))),
                None => report.unanswered.push(mismatch(None)),
                Some(fact) if fact.is_dynamic(check_tags, true) == legacy => report.agreed += 1,
                Some(fact) if fact.is_dynamic(check_tags, false) == legacy => {
                    report.agreed_without_marker += 1;
                }
                Some(fact) => report
                    .disagreed
                    .push(mismatch(Some(fact.is_dynamic(check_tags, true)))),
            }
        }
    }
}

/// The plan's answers about the nodes `lowerShow` produces, by span: the ternary, the
/// consequent and wrapping fragments, and `void 0`; and, in the DOM (on `dom_elements`, every
/// native element when `None`), about what is left of a spread-free `style` object once its
/// static keys are split out: its computed and unnamed keys, reading what they read.
fn planned_answers(
    program: &oxc_ast::ast::Program<'_>,
    facts: &solid_semantic::Facts,
    dom_elements: Option<&Option<Vec<String>>>,
) -> FxHashMap<(u32, u32), Vec<(AstType, solid_semantic::Dynamic)>> {
    struct Shows<'f> {
        facts: &'f solid_semantic::Facts,
        dom_elements: Option<&'f Option<Vec<String>>>,
        answers: FxHashMap<(u32, u32), Vec<(AstType, solid_semantic::Dynamic)>>,
    }
    impl Shows<'_> {
        fn split_style(&mut self, element: &oxc_ast::ast::JSXElement<'_>) {
            use oxc_ast::ast::*;
            let Some(dom_elements) = self.dom_elements else {
                return;
            };
            let JSXElementName::Identifier(tag) = &element.opening_element.name else {
                return;
            };
            if dom_elements
                .as_ref()
                .is_some_and(|tags| !tags.iter().any(|t| t == tag.name.as_str()))
                || element
                    .opening_element
                    .attributes
                    .iter()
                    .any(|item| matches!(item, JSXAttributeItem::SpreadAttribute(_)))
            {
                return;
            }
            for item in &element.opening_element.attributes {
                let JSXAttributeItem::Attribute(attribute) = item else {
                    continue;
                };
                let (
                    JSXAttributeName::Identifier(name),
                    Some(JSXAttributeValue::ExpressionContainer(container)),
                ) = (&attribute.name, &attribute.value)
                else {
                    continue;
                };
                let JSXExpression::ObjectExpression(object) = &container.expression else {
                    continue;
                };
                if name.name != "style"
                    || object
                        .properties
                        .iter()
                        .any(|p| matches!(p, ObjectPropertyKind::SpreadProperty(_)))
                {
                    continue;
                }
                let jsx = self.facts.jsx();
                let mut left = solid_semantic::Dynamic::default();
                for property in &object.properties {
                    let ObjectPropertyKind::ObjectProperty(property) = property else {
                        continue;
                    };
                    let named = matches!(
                        property.key,
                        PropertyKey::StaticIdentifier(_) | PropertyKey::StaticNumericLiteral(_)
                    ) || matches!(&property.key, PropertyKey::StaticStringLiteral(s) if s.value.as_str().is_some());
                    if named {
                        continue;
                    }
                    let mut parts = vec![property.value.node_id()];
                    if let Some(key) = property.key.as_expression() {
                        parts.push(key.node_id());
                    }
                    for part in parts {
                        if let Some(dynamic) = jsx.get(part) {
                            left.with_tags |= dynamic.with_tags;
                            left.without_tags |= dynamic.without_tags;
                        }
                    }
                }
                self.answers
                    .entry((object.span.start, object.span.end))
                    .or_default()
                    .push((AstType::ObjectExpression, left));
            }
        }
    }
    impl<'a> Visit<'a> for Shows<'_> {
        fn visit_jsx_element(&mut self, element: &oxc_ast::ast::JSXElement<'a>) {
            self.split_style(element);
            if let Some(lowering) = self.facts.show().get(element.node_id())
                && let Some(dynamics) =
                    solid_plan::show::dynamics(self.facts.jsx(), element, lowering)
            {
                let answers = self
                    .answers
                    .entry((element.span.start, element.span.end))
                    .or_default();
                answers.push((AstType::ConditionalExpression, dynamics.ternary));
                answers.extend(dynamics.body.map(|body| (AstType::JSXFragment, body)));
                answers.extend(
                    dynamics
                        .wrapper
                        .map(|wrapper| (AstType::JSXFragment, wrapper)),
                );
                // `void 0` reads nothing.
                answers.push((AstType::UnaryExpression, solid_semantic::Dynamic::default()));
            }
            oxc_ast_visit::walk::walk_jsx_element(self, element);
        }
    }
    let mut shows = Shows {
        facts,
        dom_elements,
        answers: FxHashMap::default(),
    };
    shows.visit_program(program);
    shows.answers
}

/// The plan's answers about the values the DOM writes at runtime from what it decided at
/// compile time: a string attribute or a bare one (a literal at the attribute's span), and a
/// confident value folded in place (a literal at the expression's span). None reads anything.
fn folded_answers(
    module: &solid_syntax::Module<'_>,
    marker: &str,
    universal: bool,
    index: &SpanIndex,
    answers: &mut FxHashMap<(u32, u32), Vec<(AstType, solid_semantic::Dynamic)>>,
) {
    use solid_plan::{AttrSlot, ComponentChild, Confident, FragmentChild, InlineValue, PlanNode};
    let built_ins = solid_compile::DEFAULT_BUILT_INS;
    let facts = analyze(
        module,
        Needs::JSX | Needs::STATIC_VALUES | Needs::BUILTIN_SHADOWING | Needs::SHOW,
        &Options {
            static_marker: marker,
            built_ins: &built_ins,
            lower_show: Some("@solidjs/web"),
            ..Options::default()
        },
    );
    let owned = solid_compile::default_built_ins();
    let options = solid_plan::PlanOptions {
        wrap_conditionals: true,
        built_ins: &owned,
        lower_show: Some("@solidjs/web"),
        universal,
        memo_wrapper: true,
        dom_elements: None,
    };
    let Ok(plans) = solid_plan::build(module, &facts, &options) else {
        return;
    };
    let spans: FxHashMap<NodeId, (u32, u32)> = index
        .0
        .iter()
        .flat_map(|(span, nodes)| nodes.iter().map(move |(id, _)| (*id, *span)))
        .collect();
    let literal = |value: &Confident| match value {
        Confident::Str(_) => AstType::StringLiteral,
        Confident::Num(_) => AstType::NumericLiteral,
        Confident::Bool(_) => AstType::BooleanLiteral,
    };
    let mut add = |span: (u32, u32), kind: AstType| {
        answers
            .entry(span)
            .or_default()
            .push((kind, solid_semantic::Dynamic::default()));
    };
    let mut stack: Vec<&PlanNode> = plans.roots.values().map(|root| &root.node).collect();
    while let Some(node) = stack.pop() {
        match node {
            PlanNode::Element(element) => {
                for slot in &element.attrs {
                    match slot {
                        AttrSlot::Inline {
                            value,
                            span,
                            expression,
                            ..
                        } => match (value, expression) {
                            (InlineValue::Text(_), _) => {
                                add((span.start, span.end), AstType::StringLiteral)
                            }
                            (InlineValue::Bare, _) => {
                                add((span.start, span.end), AstType::BooleanLiteral)
                            }
                            (InlineValue::Folded(value), Some((source, false))) => {
                                if let Some(&span) = spans.get(&source.0) {
                                    add(span, literal(value));
                                }
                            }
                            (InlineValue::Folded(_), _) => {}
                        },
                        AttrSlot::Write {
                            object,
                            class_array,
                            ..
                        } => {
                            let objects = object
                                .iter()
                                .map(|object| &**object)
                                .chain(class_array.iter().map(|array| &array.object));
                            for object in objects {
                                for property in &object.properties {
                                    if let (Some(solid_plan::Fold::Literal(fold)), Some(&span)) =
                                        (&property.fold, spans.get(&property.value.0))
                                    {
                                        add(span, literal(fold));
                                    }
                                }
                            }
                        }
                        AttrSlot::Event { .. } | AttrSlot::Ref(_) | AttrSlot::Children(_) => {}
                    }
                }
                stack.extend(element.children.iter());
            }
            PlanNode::Component(component) => {
                for child in &component.children {
                    if let ComponentChild::Node(node) = child {
                        stack.push(node);
                    }
                }
            }
            PlanNode::Fragment(fragment) => {
                for child in &fragment.children {
                    if let FragmentChild::Node(node) = child {
                        stack.push(node);
                    }
                }
            }
            PlanNode::Text { .. } | PlanNode::Insert(_) | PlanNode::Foreign(_) => {}
        }
    }
}

fn clone_with_name(options: &TransformOptions) -> TransformOptions {
    TransformOptions {
        filename: options.filename.clone(),
        ..clone(options)
    }
}

/// Checks each props object legacy's `hoistProps` considered against the rebuild's decision, in
/// the order both walks meet them: whether it is hoisted, what it captures, which temps move.
fn compare_props(
    input: &Input,
    options: &TransformOptions,
    legacy: Vec<PropsSite>,
    report: &mut FactReport,
) {
    let (outcome, new) = solid_emit_ssr::hoist::trace::capture(|| {
        solidjs_compiler::rebuilt::transform_or_reason(&input.source, Some(options))
    });
    if !matches!(outcome, Ok(Ok(_))) {
        report.props_refused += usize::from(!legacy.is_empty());
        return;
    }
    let describe = |plan: &Option<(Vec<String>, Vec<Vec<String>>)>| match plan {
        None => "kept".to_owned(),
        Some((captures, temps)) => format!("captures {captures:?}, temps {temps:?}"),
    };
    let path = input.path.display().to_string();
    // Without a getter written the rebuild skips the walk: every object keeps its literal.
    if new.is_empty() && legacy.iter().all(|(_, plan)| plan.is_none()) {
        report.props += legacy.len();
        report.props_unwalked += legacy.len();
        return;
    }
    let mut new = new.into_iter().peekable();
    for (span, plan) in legacy {
        report.props += 1;
        if let Some((_, temps)) = &plan {
            report.props_hoisted += 1;
            report.props_temps += temps.iter().map(Vec::len).sum::<usize>();
        }
        match new.peek() {
            Some((new_span, _)) if *new_span == span => {
                let (_, new_plan) = new.next().expect("peeked");
                // Generated names are compared without their numbers: legacy numbers roots in
                // its walks' order, the rebuild in source order (batch 5).
                if unnumbered(&new_plan) == unnumbered(&plan) {
                    report.props_agreed += 1;
                } else {
                    report.props_disagreed.push(PropsMismatch {
                        input: path.clone(),
                        span,
                        legacy: Some(describe(&plan)),
                        new: Some(describe(&new_plan)),
                    });
                }
            }
            _ => report.props_unanswered.push(PropsMismatch {
                input: path.clone(),
                span,
                legacy: Some(describe(&plan)),
                new: None,
            }),
        }
    }
    for (span, plan) in new {
        report.props_unanswered.push(PropsMismatch {
            input: path.clone(),
            span,
            legacy: None,
            new: Some(describe(&plan)),
        });
    }
}

/// A hoisted-props plan with each generated name's number dropped (`_v$12` → `_v$`).
#[allow(clippy::type_complexity)]
fn unnumbered(
    plan: &Option<(Vec<String>, Vec<Vec<String>>)>,
) -> Option<(Vec<String>, Vec<Vec<String>>)> {
    let name = |name: &String| match name.rfind('$') {
        Some(dollar)
            if name.starts_with('_') && name[dollar + 1..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            name[..=dollar].to_owned()
        }
        _ => name.clone(),
    };
    plan.as_ref().map(|(captures, temps)| {
        (
            captures.iter().map(name).collect(),
            temps
                .iter()
                .map(|temps| temps.iter().map(name).collect())
                .collect(),
        )
    })
}

fn clone(options: &TransformOptions) -> TransformOptions {
    TransformOptions {
        generate: options.generate.clone(),
        hydratable: options.hydratable,
        static_marker: options.static_marker.clone(),
        renderers: options.renderers.as_ref().map(|renderers| {
            renderers
                .iter()
                .map(|r| solidjs_compiler::RendererOption {
                    name: r.name.clone(),
                    module_name: r.module_name.clone(),
                    elements: r.elements.clone(),
                })
                .collect()
        }),
        ..Default::default()
    }
}

/// Checks each static value legacy read at an identifier against the static-values fact computed
/// with the mode's timing.
#[allow(clippy::too_many_arguments)]
fn compare_values(
    input: &Input,
    mode: &'static str,
    module: &solid_syntax::Module<'_>,
    marker: &str,
    collect_at: CollectAt,
    index: &SpanIndex,
    lookups: Vec<((u32, u32), StaticLookup)>,
    report: &mut FactReport,
) {
    if lookups.is_empty() {
        return;
    }
    let built_ins = solid_compile::DEFAULT_BUILT_INS;
    let facts = analyze(
        module,
        Needs::JSX | Needs::STATIC_VALUES | Needs::SHOW,
        &Options {
            static_marker: marker,
            built_ins: &built_ins,
            lower_show: Some("@solidjs/web"),
            collect_at,
            ..Options::default()
        },
    );
    let values = facts.static_values();
    // Legacy also evaluates initializers as it learns their bindings, in functions inside JSX
    // too; only reads inside JSX outside any such function are the transform's.
    let (roots, functions) = jsx_spans(&module.program);
    let innermost = |spans: &[(u32, u32)], span: (u32, u32)| {
        spans
            .iter()
            .filter(|&&(start, end)| start <= span.0 && span.1 <= end)
            .map(|&(start, _)| start)
            .max()
    };
    let in_jsx = |span: (u32, u32)| match innermost(&roots, span) {
        Some(root) => innermost(&functions, span).is_none_or(|function| function < root),
        None => false,
    };
    for (span, lookup) in lookups {
        if !in_jsx(span) {
            continue;
        }
        report.values += 1;
        // An identifier legacy generated (spanned like the node it stands for) is no reference
        // in the source.
        let Some(reference) = index.0.get(&span).and_then(|nodes| {
            nodes
                .iter()
                .find(|(_, kind)| *kind == AstType::IdentifierReference)
        }) else {
            report.values_generated += 1;
            continue;
        };
        let visible = values.get(reference.0);
        let mismatch = |new: String| ValueMismatch {
            mode,
            input: input.path.display().to_string(),
            span,
            legacy: format!("{lookup:?}"),
            new,
            text: input
                .source
                .get(span.0 as usize..span.1 as usize)
                .unwrap_or("")
                .to_owned(),
        };
        let Some(visible) = visible else {
            report.values_unanswered.push(mismatch("none".into()));
            continue;
        };
        if *visible == solid_semantic::Visible::Unknown {
            report.values_unknown += 1;
            continue;
        }
        let agrees = match &lookup {
            StaticLookup::Value(legacy) => {
                let new = visible.value();
                match (legacy, new) {
                    (None, None) => true,
                    (Some(StaticAnswer::String(a)), Some(StaticValue::String(b))) => a == b,
                    (Some(StaticAnswer::Number(a)), Some(StaticValue::Number(b))) => {
                        a.to_bits() == b.to_bits()
                    }
                    _ => false,
                }
            }
            StaticLookup::Flag(legacy) => *legacy == visible.flag(),
        };
        if agrees {
            report.values_agreed += 1;
            if collect_at == CollectAt::StatementStart {
                report.values_agreed_ssr += 1;
            }
        } else {
            report.values_disagreed.push(mismatch(format!(
                "{:?} {:?}",
                visible.value(),
                visible.flag()
            )));
        }
    }
}

/// The spans of the outermost JSX elements and fragments, sorted.
/// Spans, as `(start, end)`.
type SpanList = Vec<(u32, u32)>;

/// The fragments in native elements' child holes (which the universal transform lowers before
/// it classifies the hole's condition), and the functions and elements whose values hide one.
#[derive(Default)]
struct LoweredFragments {
    fragments: SpanList,
    /// The elements in those holes: a call once lowered, which a test reads as reactive.
    elements: SpanList,
    /// The condition tests in those holes (a conditional's test, an `&&`'s left side).
    tests: SpanList,
    /// Functions and elements: a fragment inside one is not read where the node holding it is.
    boundaries: SpanList,
    /// Inside a native element's child hole.
    in_hole: u32,
}

impl LoweredFragments {
    /// Whether the node at `span` (not a fragment itself) holds such a fragment whose lowered
    /// value it reads: one with no function or element between them.
    fn holds(&self, span: (u32, u32)) -> bool {
        Self::reads(&self.fragments, &self.boundaries, span)
    }

    /// Whether the node at `span` (not an element itself) holds an element of a hole whose
    /// lowered call it reads: one with no function or other element between them.
    fn test_holds_element(&self, span: (u32, u32)) -> bool {
        self.tests.contains(&span) && Self::reads(&self.elements, &self.boundaries, span)
    }

    fn reads(nodes: &SpanList, boundaries: &SpanList, span: (u32, u32)) -> bool {
        let inside =
            |outer: (u32, u32), inner: (u32, u32)| outer.0 <= inner.0 && inner.1 <= outer.1;
        nodes.iter().any(|&fragment| {
            fragment != span
                && inside(span, fragment)
                && !boundaries.iter().any(|&boundary| {
                    boundary != span
                        && boundary != fragment
                        && inside(span, boundary)
                        && inside(boundary, fragment)
                })
        })
    }
}

impl<'a> Visit<'a> for LoweredFragments {
    fn visit_jsx_fragment(&mut self, fragment: &oxc_ast::ast::JSXFragment<'a>) {
        if self.in_hole > 0 {
            self.fragments
                .push((fragment.span.start, fragment.span.end));
        }
        oxc_ast_visit::walk::walk_jsx_fragment(self, fragment);
    }
    fn visit_jsx_element(&mut self, element: &oxc_ast::ast::JSXElement<'a>) {
        use oxc_ast::ast::{JSXChild, JSXElementName};
        self.boundaries.push((element.span.start, element.span.end));
        if self.in_hole > 0 {
            self.elements.push((element.span.start, element.span.end));
        }
        let native = match &element.opening_element.name {
            JSXElementName::Identifier(_) | JSXElementName::NamespacedName(_) => true,
            JSXElementName::IdentifierReference(_)
            | JSXElementName::MemberExpression(_)
            | JSXElementName::ThisExpression(_) => false,
        };
        self.visit_jsx_opening_element(&element.opening_element);
        for child in &element.children {
            match child {
                JSXChild::ExpressionContainer(container) if native => {
                    self.in_hole += 1;
                    self.visit_jsx_expression_container(container);
                    self.in_hole -= 1;
                }
                child => self.visit_jsx_child(child),
            }
        }
    }
    fn visit_conditional_expression(
        &mut self,
        conditional: &oxc_ast::ast::ConditionalExpression<'a>,
    ) {
        if self.in_hole > 0 {
            let span = oxc_span::GetSpan::span(&conditional.test);
            self.tests.push((span.start, span.end));
        }
        oxc_ast_visit::walk::walk_conditional_expression(self, conditional);
    }
    fn visit_logical_expression(&mut self, logical: &oxc_ast::ast::LogicalExpression<'a>) {
        if self.in_hole > 0 && logical.operator == oxc_syntax::operator::LogicalOperator::And {
            let span = oxc_span::GetSpan::span(&logical.left);
            self.tests.push((span.start, span.end));
        }
        oxc_ast_visit::walk::walk_logical_expression(self, logical);
    }
    fn visit_function(
        &mut self,
        function: &oxc_ast::ast::Function<'a>,
        flags: oxc_syntax::scope::ScopeFlags,
    ) {
        self.boundaries
            .push((function.span.start, function.span.end));
        oxc_ast_visit::walk::walk_function(self, function, flags);
    }
    fn visit_arrow_function_expression(
        &mut self,
        arrow: &oxc_ast::ast::ArrowFunctionExpression<'a>,
    ) {
        self.boundaries.push((arrow.span.start, arrow.span.end));
        oxc_ast_visit::walk::walk_arrow_function_expression(self, arrow);
    }
}

fn lowered_fragments(program: &oxc_ast::ast::Program<'_>) -> LoweredFragments {
    let mut found = LoweredFragments::default();
    found.visit_program(program);
    found
}

/// The spans of every JSX element and fragment, and of every function inside one.
fn jsx_spans(program: &oxc_ast::ast::Program<'_>) -> (SpanList, SpanList) {
    #[derive(Default)]
    struct Spans {
        roots: SpanList,
        functions: SpanList,
        /// Inside a root.
        depth: u32,
    }
    impl<'a> Visit<'a> for Spans {
        fn visit_jsx_element(&mut self, element: &oxc_ast::ast::JSXElement<'a>) {
            self.roots.push((element.span.start, element.span.end));
            self.depth += 1;
            oxc_ast_visit::walk::walk_jsx_element(self, element);
            self.depth -= 1;
        }
        fn visit_jsx_fragment(&mut self, fragment: &oxc_ast::ast::JSXFragment<'a>) {
            self.roots.push((fragment.span.start, fragment.span.end));
            self.depth += 1;
            oxc_ast_visit::walk::walk_jsx_fragment(self, fragment);
            self.depth -= 1;
        }
        fn visit_function(
            &mut self,
            function: &oxc_ast::ast::Function<'a>,
            flags: oxc_syntax::scope::ScopeFlags,
        ) {
            if self.depth > 0 {
                self.functions
                    .push((function.span.start, function.span.end));
            }
            oxc_ast_visit::walk::walk_function(self, function, flags);
        }
        fn visit_arrow_function_expression(
            &mut self,
            arrow: &oxc_ast::ast::ArrowFunctionExpression<'a>,
        ) {
            if self.depth > 0 {
                self.functions.push((arrow.span.start, arrow.span.end));
            }
            oxc_ast_visit::walk::walk_arrow_function_expression(self, arrow);
        }
    }
    let mut spans = Spans::default();
    spans.visit_program(program);
    (spans.roots, spans.functions)
}
