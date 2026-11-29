//! Fact-level comparison: every JSX classification question the legacy compiler asks while
//! compiling must get the same answer from `solid_semantic`, which computes its facts once on
//! the untouched tree.

use oxc_allocator::Allocator;
use oxc_ast::{AstKind, AstType};
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
use solid_kernel::Document;
use solid_legacy::TransformOptions;
use solid_semantic::{Needs, Options, analyze};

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
        let planned = planned_answers(&module.program, &facts);
        let options = TransformOptions {
            filename: Some(input.filename.clone()),
            ..clone(options)
        };
        let (_, decisions) = solid_legacy::capture_classification(|| {
            solid_legacy::transform(input.source.clone(), Some(options))
        });
        for ((start, end, check_tags), legacy, kind) in decisions {
            report.questions += 1;
            let nodes = index.0.get(&(start, end));
            let rewritten = nodes.is_some_and(|nodes| nodes.iter().all(|(_, k)| *k != kind));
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
            match answer {
                _ if rewritten && !plan.is_empty() => {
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
/// consequent and wrapping fragments, and `void 0`.
fn planned_answers(
    program: &oxc_ast::ast::Program<'_>,
    facts: &solid_semantic::Facts,
) -> FxHashMap<(u32, u32), Vec<(AstType, solid_semantic::Dynamic)>> {
    struct Shows<'f> {
        facts: &'f solid_semantic::Facts,
        answers: FxHashMap<(u32, u32), Vec<(AstType, solid_semantic::Dynamic)>>,
    }
    impl<'a> Visit<'a> for Shows<'_> {
        fn visit_jsx_element(&mut self, element: &oxc_ast::ast::JSXElement<'a>) {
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
        answers: FxHashMap::default(),
    };
    shows.visit_program(program);
    shows.answers
}

fn clone(options: &TransformOptions) -> TransformOptions {
    TransformOptions {
        generate: options.generate.clone(),
        hydratable: options.hydratable,
        static_marker: options.static_marker.clone(),
        renderers: options.renderers.as_ref().map(|renderers| {
            renderers
                .iter()
                .map(|r| solid_legacy::RendererOption {
                    name: r.name.clone(),
                    module_name: r.module_name.clone(),
                    elements: r.elements.clone(),
                })
                .collect()
        }),
        ..Default::default()
    }
}
