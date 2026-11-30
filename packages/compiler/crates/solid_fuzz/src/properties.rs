//! Properties every outcome must have, checked without a second compiler
//! (`docs/legacy-removal.md` §4.4). A violation comes back as a [`Difference`] whose `field`
//! names the property, so findings, the gate and shrinking treat it as a difference.

use std::panic::resume_unwind;

use oxc_allocator::Allocator;
use oxc_ast_visit::VisitMut;
use oxc_span::{SPAN, SourceType, Span};
use solid_compile::{
    DomOptions, DynamicOptions, Generate, SsrOptions, TransformOptions, Transformed,
    UniversalOptions,
};
use solid_diff::tasks::{TaskKind, vite_chain_refused};
use solid_diff::{
    Compiler, Coverage, Difference, Input, InputKind, Outcome, Rebuilt, Task, rebuild_coverage,
};
use solid_kernel::Document;

/// What one input's checks covered.
#[derive(Clone, Copy, Debug, Default)]
pub struct Checked {
    /// Outputs parsed, reprinted and searched for undeclared names.
    pub outputs: u64,
    /// Modes compiled with and without spans, both to code or both refused.
    pub spans: u64,
}

/// The properties of one input under `tasks`, and span independence under each mode.
pub fn violations(input: &Input, tasks: &[Task], checked: &mut Checked) -> Vec<Difference> {
    let mut found = Vec::new();
    let checkable = checkable(input);
    for task in tasks.iter().filter(|task| task.applies_to(input)) {
        let outcome = Rebuilt.run(task, input);
        // Determinism: the same outcome again, on another thread (no state leaks between
        // calls or lives in a thread-local).
        let again = std::thread::scope(|scope| {
            scope
                .spawn(|| Rebuilt.run(task, input))
                .join()
                .unwrap_or_else(|payload| resume_unwind(payload))
        });
        if let Some(field) = first_field(&outcome, &again) {
            found.push(violation(
                task,
                input,
                "deterministic",
                field,
                format!("{field} changed on a second run"),
            ));
        }
        // A pass with nothing to do (or an input it cannot parse) returns the source as it is.
        // A module the rebuild refuses is legacy's output, not checked until the refusals are
        // gone (`--legacy` compares it instead).
        if outcome.error.is_none()
            && checkable
            && emits_code(task)
            && outcome.code != input.source
            && !refused(task, input)
        {
            checked.outputs += 1;
            output(task, input, &outcome.code, &mut found);
        }
    }
    if tasks.iter().any(|task| task.name == "jsx/dom") {
        spans(input, &mut found, checked);
    }
    found
}

fn violation(
    task: &Task,
    input: &Input,
    property: &'static str,
    expected: &str,
    actual: String,
) -> Difference {
    Difference {
        task: task.name.clone(),
        input: input.path.clone(),
        field: property,
        expected: expected.to_owned(),
        actual,
    }
}

fn first_field(a: &Outcome, b: &Outcome) -> Option<&'static str> {
    [
        ("code", a.code == b.code),
        ("map", a.map == b.map),
        ("css", a.css == b.css),
        ("css_hash", a.css_hash == b.css_hash),
        ("meta", a.meta == b.meta),
        ("error", a.error == b.error),
    ]
    .into_iter()
    .find(|(_, same)| !same)
    .map(|(field, _)| field)
}

/// Whether the outputs of `input` are expected to have the output properties: the input parses
/// (the passes take a module with errors the parser recovers from, an `export` in a function,
/// and print it back), and holds none of the [`known_defect`]s.
fn checkable(input: &Input) -> bool {
    if input.kind == InputKind::Tsrx {
        return true;
    }
    let allocator = Allocator::default();
    let Ok(module) =
        solid_syntax::parse(&allocator, &Document::new(&input.source, &input.filename))
    else {
        return false;
    };
    known_defect(&module.program).is_none()
}

/// The output defects legacy and the rebuild share, each left for an intended output change
/// (`docs/legacy-removal.md`, step 5): the input construct whose output does not parse.
///
/// - `keyword member`: a JSX member name whose object is a reserved word (`<class.v />`) is
///   written as the expression `class.v`.
/// - `dashed name`: a JSX member name or a `prop:` attribute with a dash (`<e-.m />`,
///   `prop:a-b`) is written as an identifier or a property name.
/// - `JSX operand`: JSX as an operand of a comparison (`<`, `>`, `<=`, `>=`) or of TypeScript's `!`
///   (`(<a />) < b`, `(<a />)!`) is printed without its parentheses, and so is a comparison
///   operand of a comparison (`(a < b) > c`), which then reads as JSX; so is a TypeScript `as`
///   or `satisfies` before `<` (`(e as T) < b`), which then reads as type arguments.
pub fn known_defect(program: &oxc_ast::ast::Program<'_>) -> Option<&'static str> {
    use oxc_ast::ast::{
        BinaryExpression, Expression, JSXAttributeName, JSXMemberExpression,
        JSXMemberExpressionObject, TSNonNullExpression,
    };
    struct Known(Option<&'static str>);
    impl<'a> oxc_ast_visit::Visit<'a> for Known {
        fn visit_jsx_member_expression(&mut self, member: &JSXMemberExpression<'a>) {
            if member.property.name.contains('-') {
                self.0 = Some("dashed name");
            }
            if let JSXMemberExpressionObject::IdentifierReference(identifier) = &member.object {
                if oxc_syntax::keyword::is_reserved_keyword(&identifier.name) {
                    self.0 = Some("keyword member");
                } else if identifier.name.contains('-') {
                    self.0 = Some("dashed name");
                }
            }
            oxc_ast_visit::walk::walk_jsx_member_expression(self, member);
        }
        fn visit_jsx_attribute_name(&mut self, name: &JSXAttributeName<'a>) {
            if let JSXAttributeName::NamespacedName(name) = name
                && name.namespace.name == "prop"
                && name.name.name.contains('-')
            {
                self.0 = Some("dashed name");
            }
        }
        fn visit_binary_expression(&mut self, binary: &BinaryExpression<'a>) {
            let jsx = |expression: &Expression<'_>| {
                matches!(
                    expression,
                    Expression::JSXElement(_) | Expression::JSXFragment(_)
                )
            };
            let relational = |expression: &Expression<'_>| matches!(expression, Expression::BinaryExpression(inner) if inner.operator.is_compare());
            if binary.operator.is_compare()
                && [&binary.left, &binary.right]
                    .into_iter()
                    .any(|operand| jsx(operand) || relational(operand))
            {
                self.0 = Some("JSX operand");
            }
            // `(e as T) < b` is printed `e as T < b`, which parses as type arguments.
            if binary.operator == oxc_syntax::operator::BinaryOperator::LessThan
                && matches!(
                    binary.left,
                    Expression::TSAsExpression(_) | Expression::TSSatisfiesExpression(_)
                )
            {
                self.0 = Some("JSX operand");
            }
            oxc_ast_visit::walk::walk_binary_expression(self, binary);
        }
        fn visit_ts_non_null_expression(&mut self, non_null: &TSNonNullExpression<'a>) {
            if matches!(
                non_null.expression,
                Expression::JSXElement(_) | Expression::JSXFragment(_)
            ) {
                self.0 = Some("JSX operand");
            }
            oxc_ast_visit::walk::walk_ts_non_null_expression(self, non_null);
        }
    }
    let mut known = Known(None);
    oxc_ast_visit::Visit::visit_program(&mut known, program);
    known.0
}

/// Whether the host compiled `input` with legacy under `task`: a `transform` the rebuild
/// refuses (in the Vite chain, the module as `transform` receives it).
pub fn refused(task: &Task, input: &Input) -> bool {
    match &task.kind {
        TaskKind::Transform(_) => {
            matches!(rebuild_coverage(task, input), Some(Coverage::Fallback(_)))
        }
        TaskKind::ViteChain { ssr } => vite_chain_refused(input, *ssr),
        _ => false,
    }
}

/// Every task returns code, except the typecheck projection, which returns TSX checked by its own
/// tests.
fn emits_code(task: &Task) -> bool {
    !matches!(task.kind, TaskKind::TsrxProjection)
}

/// The output parses as a module, as the compiler parses its input (with the input's dialect:
/// the passes before the JSX transform keep JSX and types), printing it again gives the same
/// code up to whitespace and comments, and it declares every element and template name it reads.
fn output(task: &Task, input: &Input, code: &str, found: &mut Vec<Difference>) {
    let source_type = match input.kind {
        InputKind::Tsrx => SourceType::tsx(),
        _ => SourceType::from_path(&input.filename).unwrap_or_else(|_| SourceType::tsx()),
    };
    let allocator = Allocator::default();
    let document = Document::new(code, &input.filename);
    let module = match solid_syntax::parse_as(&allocator, &document, source_type) {
        Ok(module) => module,
        Err(error) => {
            found.push(violation(task, input, "parses", "", error.message));
            return;
        }
    };
    // Layout and comments aside: comments inside a call's arguments reflow, a static marker
    // before a parenthesized expression is not kept, and oxc prints `a < b > (c)` in TypeScript
    // the way it prints `a<b>(c)`.
    let reprinted = solid_kernel::print(&module.program, None).code;
    let reparsed_allocator = Allocator::default();
    let reparsed = solid_syntax::parse_as(
        &reparsed_allocator,
        &Document::new(&reprinted, &input.filename),
        source_type,
    );
    let bare = |text: &str, program: Option<&oxc_ast::ast::Program<'_>>| {
        let mut kept = String::with_capacity(text.len());
        let mut at = 0;
        for comment in program.map_or(&[][..], |program| &program.comments[..]) {
            kept.push_str(&text[at..comment.span.start as usize]);
            at = comment.span.end as usize;
        }
        kept.push_str(&text[at..]);
        kept.split_whitespace().collect::<String>()
    };
    if bare(
        &reprinted,
        reparsed.as_ref().ok().map(|module| &module.program),
    ) != bare(code, Some(&module.program))
    {
        found.push(violation(task, input, "reprints", code, reprinted));
    }
    let semantic = oxc_semantic::SemanticBuilder::new()
        .build(&module.program)
        .semantic;
    let mut undeclared: Vec<&str> = semantic
        .scoping()
        .root_unresolved_references()
        .keys()
        .map(|name| name.as_str())
        .filter(|name| {
            (name.starts_with("_el$") || name.starts_with("_tmpl$")) && !input.source.contains(name)
        })
        .collect();
    undeclared.sort_unstable();
    if !undeclared.is_empty() {
        found.push(violation(
            task,
            input,
            "declares",
            "",
            undeclared.join(", "),
        ));
    }
}

struct ClearSpans;

impl<'a> VisitMut<'a> for ClearSpans {
    fn visit_span(&mut self, span: &mut Span) {
        *span = SPAN;
    }
}

/// Span independence: under each mode, the module with every span cleared compiles as it does
/// with them. Modules with comments are left out (comments are placed by position), and so is
/// SSR's `hoistProps` (its sites are keyed by span, as legacy's are).
fn spans(input: &Input, found: &mut Vec<Difference>, checked: &mut Checked) {
    if input.kind != InputKind::Jsx {
        return;
    }
    let elements: Vec<String> = ELEMENTS.iter().map(|tag| (*tag).to_owned()).collect();
    for (name, generate) in modes(&elements) {
        let with = compile(input, clone(&generate), false);
        let without = compile(input, generate, true);
        let (Some(with), Some(without)) = (with, without) else {
            continue;
        };
        checked.spans += 1;
        if with != without {
            found.push(Difference {
                task: format!("spans/{name}"),
                input: input.path.clone(),
                field: "span-independent",
                expected: with.unwrap_or_else(|reason| format!("<{reason}>")),
                actual: without.unwrap_or_else(|reason| format!("<{reason}>")),
            });
        }
    }
}

/// The code, or what the transform gave instead (`refused: …`, `error`); `None` when the module
/// does not parse or holds a comment.
fn compile(input: &Input, generate: Generate<'_>, clear: bool) -> Option<Result<String, String>> {
    let allocator = Allocator::default();
    let document = Document::new(&input.source, &input.filename);
    let mut module = solid_syntax::parse(&allocator, &document).ok()?;
    if !module.program.comments.is_empty() {
        return None;
    }
    if clear {
        ClearSpans.visit_program(&mut module.program);
    }
    let built_ins = solid_compile::default_built_ins();
    let options = TransformOptions {
        filename: Some(&input.filename),
        require_import_source: None,
        tsrx: false,
        source_map: false,
        static_marker: "@static",
        built_ins: &built_ins,
        lower_show: true,
        generate,
        passes: Default::default(),
    };
    Some(
        match solid_compile::transform_module(&allocator, module, &options) {
            Ok(Transformed::Output(output)) => Ok(output.code),
            Ok(Transformed::Unsupported(unsupported)) => {
                Err(format!("refused: {}", unsupported.reason))
            }
            Err(_) => Err("error".to_owned()),
        },
    )
}

const ELEMENTS: &[&str] = &[
    "div", "span", "b", "i", "p", "a", "li", "ul", "em", "header", "section", "article", "main",
    "button", "input",
];

fn dom() -> DomOptions<'static> {
    DomOptions {
        module_name: "@solidjs/web",
        hydratable: false,
        context_to_custom_elements: true,
        omit_quotes: true,
        omit_attribute_spacing: true,
        inline_styles: true,
        omit_nested_closing_tags: false,
        omit_last_closing_tag: true,
        validate: true,
        wrap_conditionals: true,
        effect_wrapper: Some("effect"),
        dev: false,
        delegate_events: true,
        delegated_events: &[],
        memo_wrapper: Some("memo"),
        binding_names: false,
        location_base: None,
        component_names: false,
    }
}

fn modes(elements: &[String]) -> Vec<(&'static str, Generate<'_>)> {
    vec![
        ("dom", Generate::Dom(dom())),
        (
            "ssr",
            Generate::Ssr(SsrOptions {
                module_name: "@solidjs/web",
                hydratable: false,
                validate: true,
                wrap_conditionals: true,
                memo_wrapper: Some("memo"),
                component_names: false,
                location_base: None,
                hoist_props: false,
                dev: false,
            }),
        ),
        (
            "universal",
            Generate::Universal(UniversalOptions {
                module_name: "r-custom",
                effect_wrapper: Some("effect"),
                memo_wrapper: Some("memo"),
                wrap_conditionals: true,
            }),
        ),
        (
            "dynamic",
            Generate::Dynamic(DynamicOptions {
                dom: dom(),
                module_name: "r-custom",
                elements,
            }),
        ),
    ]
}

fn clone<'o>(generate: &Generate<'o>) -> Generate<'o> {
    match generate {
        Generate::Dom(dom) => Generate::Dom(DomOptions { ..*dom }),
        Generate::Ssr(ssr) => Generate::Ssr(SsrOptions { ..*ssr }),
        Generate::Universal(universal) => Generate::Universal(*universal),
        Generate::Dynamic(dynamic) => Generate::Dynamic(DynamicOptions {
            dom: DomOptions { ..dynamic.dom },
            ..*dynamic
        }),
    }
}
