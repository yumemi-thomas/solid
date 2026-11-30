//! Running the checks on fuzzed inputs, and shrinking what they find.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use solid_diff::{
    Canonicalized, Compiler, Coverage, Difference, Input, InputKind, Legacy, Rebuilt, Task,
    all_tasks, compare, rebuild_coverage,
};

use crate::generate::{self, Rng};
use crate::properties::Checked;

/// What an iteration starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Generate,
    Mutate,
    /// Even iterations generate, odd ones mutate.
    Both,
}

/// What an input is checked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// The properties of every outcome ([`crate::properties`]).
    Properties,
    /// The rebuild's outcome equals legacy's, byte for byte. Goes with legacy.
    Legacy,
}

pub struct Config<'a> {
    pub seed: u64,
    pub check: Check,
    /// The first iteration index, and how many to run.
    pub start: u64,
    pub iterations: u64,
    pub threads: usize,
    pub mode: Mode,
    pub tasks: &'a [Task],
    /// The inputs `Mode::Mutate` starts from.
    pub seeds: &'a [Input],
}

/// The tasks a short run compares: every mode, the options with their own code paths, and the
/// other passes. [`all_tasks`] for a long run.
pub fn gate_tasks() -> Vec<Task> {
    const NAMES: &[&str] = &[
        "jsx/dom",
        "jsx/dom-hydratable",
        "jsx/dom-hydratable-dev",
        "jsx/ssr",
        "jsx/ssr-hydratable",
        "jsx/dom/source-map",
        "jsx/dom/dev",
        "jsx/dom/source-names",
        "jsx/dom/no-wrap-conditionals",
        "jsx/ssr/source-map",
        "jsx/ssr/dev",
        "jsx/ssr/hoist-props-off",
        "jsx/universal",
        "jsx/universal/source-map",
        "jsx/universal/effect-wrapper-off",
        "jsx/dynamic",
        "jsx/dynamic/source-map",
        "jsx/dynamic-hydratable",
        "lazy",
        "refresh/vite",
        "source-names",
        "server-fn/server",
        "server-fn/client",
        "vite/client-dev",
        "vite/ssr",
    ];
    all_tasks()
        .into_iter()
        .filter(|task| NAMES.contains(&task.name.as_str()))
        .collect()
}

/// [`all_tasks`] when `all`, else [`gate_tasks`].
pub fn all_tasks_or_gate(all: bool) -> Vec<Task> {
    if all { all_tasks() } else { gate_tasks() }
}

/// The inputs mutation starts from: the JSX probes, fixtures and corpus files small enough to
/// mutate quickly.
pub fn seeds() -> Vec<Input> {
    solid_diff::inputs::discover()
        .into_iter()
        .filter(|input| input.kind == InputKind::Jsx && input.source.len() <= 4_000)
        .collect()
}

/// The input of iteration `index`.
pub fn input(seed: u64, index: u64, mode: Mode, seeds: &[Input]) -> Input {
    let mut rng = Rng::for_iteration(seed, index);
    let mutate = match mode {
        Mode::Generate => false,
        Mode::Mutate => true,
        Mode::Both => index % 2 == 1,
    };
    let (filename, source) = if mutate && !seeds.is_empty() {
        let from = rng.pick(seeds);
        (
            from.filename.clone(),
            generate::mutate(&mut rng, &from.source),
        )
    } else {
        (format!("fuzz-{index}.tsx"), generate::module(&mut rng))
    };
    Input {
        path: PathBuf::from(format!("fuzz/{seed:x}/{index}/{filename}")),
        kind: InputKind::of(&filename),
        filename,
        source,
    }
}

/// The violations (or differences from legacy) on one input, or the panic message if a
/// compiler panicked.
pub fn check(check: Check, input: &Input, tasks: &[Task]) -> Result<Vec<Difference>, String> {
    check_counted(check, input, tasks, &mut Checked::default())
}

fn check_counted(
    check: Check,
    input: &Input,
    tasks: &[Task],
    checked: &mut Checked,
) -> Result<Vec<Difference>, String> {
    catch_unwind(AssertUnwindSafe(|| match check {
        Check::Properties => crate::properties::violations(input, tasks, checked),
        // Shapes the rebuild compiles differently from legacy on purpose, too common for
        // `KNOWN`; the property check still covers them.
        Check::Legacy if intended_shape(input) => Vec::new(),
        // Up to numbering: the rebuild lays roots out in source order (batch 5).
        Check::Legacy => unintended(
            compare(
                &Canonicalized(&Legacy),
                &Canonicalized(&Rebuilt),
                std::slice::from_ref(input),
                tasks,
                1,
            )
            .differences,
        ),
    }))
    .map_err(|payload| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_else(|| "a panic".to_owned())
    })
}

/// The differences the intended output changes of `docs/simplification.md` do not explain,
/// until the check compares properties instead of legacy (`docs/legacy-removal.md` §4.4). The
/// ones too common for `KNOWN`:
///
/// - Step 18: in dynamic mode, the universal renderer's helpers the DOM has no helper of that
///   name for are `_$createElement`, not `_$createElement2` (and the map follows the code).
/// - Step 4: the DOM spans a fragment's array like the fragment, not like its first child. Only
///   the map moves: a map difference in `jsx/dom/source-map` or `vite/client-dev` whose code
///   agrees.
/// - Step 13: an `import` or `export` outside the module top is a compile error, so every field
///   of a task whose error is that one moves (mutation moves import lines into functions).
/// - Batch 4 follow-up A: so is a component ref that is an optional chain other than `a?.b`
///   (`solid/ref-optional-target`; mutation copies the probes' refs onto other tags).
fn unintended(differences: Vec<Difference>) -> Vec<Difference> {
    const ERRORS: [&str; 2] = [
        "import and export declarations are only allowed at the top level of a module",
        "A component ref cannot be an optional chain other than `object?.property`",
    ];
    let misplaced: Vec<String> = differences
        .iter()
        .filter(|difference| {
            difference.field == "error"
                && ERRORS.iter().any(|error| difference.actual.contains(error))
        })
        .map(|difference| difference.task.clone())
        .collect();
    let differences: Vec<Difference> = differences
        .into_iter()
        .filter(|difference| !misplaced.contains(&difference.task))
        .collect();
    let renamed = |difference: &Difference| {
        difference.task.starts_with("jsx/dynamic")
            && difference.field == "code"
            && unsuffixed(&difference.expected) == difference.actual
    };
    let explained: Vec<String> = differences
        .iter()
        .filter(|difference| renamed(difference))
        .map(|difference| difference.task.clone())
        .collect();
    let code_moved: Vec<String> = differences
        .iter()
        .filter(|difference| difference.field != "map")
        .map(|difference| difference.task.clone())
        .collect();
    let fragment_span = |difference: &Difference| {
        matches!(
            difference.task.as_str(),
            "jsx/dom/source-map" | "vite/client-dev"
        ) && difference.field == "map"
            && !code_moved.contains(&difference.task)
    };
    differences
        .into_iter()
        .filter(|difference| {
            !(renamed(difference)
                || fragment_span(difference)
                || difference.field == "map" && explained.contains(&difference.task))
        })
        .collect()
}

/// Whether the input holds a shape the rebuild compiles differently from legacy on purpose:
/// a JSX attribute whose value is an object literal the rebuild passes as written (JSX, a method
/// or an accessor inside, here or in a nested object), an `&&` whose non-boolean left holds
/// JSX (not memoized: legacy read the left twice), or a child property (`textContent`,
/// `innerText`, `innerHTML`) whose value is a boolean, a logical or a conditional expression.
fn intended_shape(input: &Input) -> bool {
    use oxc_ast::ast::{
        BinaryOperator, Expression, JSXAttribute, JSXAttributeValue, LogicalExpression,
        LogicalOperator, ObjectExpression, ObjectPropertyKind, PropertyKind, UnaryOperator,
    };
    use oxc_ast_visit::Visit;
    fn plain(object: &ObjectExpression<'_>) -> bool {
        object.properties.iter().all(|property| match property {
            ObjectPropertyKind::SpreadProperty(_) => true,
            ObjectPropertyKind::ObjectProperty(property) => {
                !property.method
                    && property.kind == PropertyKind::Init
                    && match &property.value {
                        Expression::ObjectExpression(nested) => plain(nested),
                        _ => true,
                    }
            }
        })
    }
    #[derive(Default)]
    struct HasJsx(bool);
    impl<'a> Visit<'a> for HasJsx {
        fn visit_jsx_element(&mut self, _: &oxc_ast::ast::JSXElement<'a>) {
            self.0 = true;
        }
        fn visit_jsx_fragment(&mut self, _: &oxc_ast::ast::JSXFragment<'a>) {
            self.0 = true;
        }
    }
    #[derive(Default)]
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn visit_jsx_attribute(&mut self, attribute: &JSXAttribute<'a>) {
            // Batch 6: SSR writes no content for a boolean child property, and a hydratable
            // `textContent`'s `value || " "` lowers no condition inside it.
            if let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
                && matches!(
                    &attribute.name,
                    oxc_ast::ast::JSXAttributeName::Identifier(name)
                        if matches!(name.name.as_str(), "textContent" | "innerText" | "innerHTML")
                )
                && matches!(
                    container
                        .expression
                        .as_expression()
                        .map(Expression::get_inner_expression),
                    Some(
                        Expression::BooleanLiteral(_)
                            | Expression::LogicalExpression(_)
                            | Expression::ConditionalExpression(_)
                    )
                )
            {
                self.0 = true;
            }
            if let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
                && let Some(expression) = container.expression.as_expression()
            {
                let objects: Vec<&ObjectExpression<'a>> = match expression.get_inner_expression() {
                    Expression::ObjectExpression(object) => vec![object],
                    Expression::ArrayExpression(array) => array
                        .elements
                        .iter()
                        .filter_map(|element| match element {
                            oxc_ast::ast::ArrayExpressionElement::ObjectExpression(object) => {
                                Some(&**object)
                            }
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                for object in objects {
                    let mut jsx = HasJsx::default();
                    jsx.visit_object_expression(object);
                    if jsx.0 || !plain(object) {
                        self.0 = true;
                    }
                }
            }
            oxc_ast_visit::walk::walk_jsx_attribute(self, attribute);
        }

        fn visit_logical_expression(&mut self, logical: &LogicalExpression<'a>) {
            let boolean = match &logical.left {
                Expression::BinaryExpression(binary) => matches!(
                    binary.operator,
                    BinaryOperator::Equality
                        | BinaryOperator::Inequality
                        | BinaryOperator::StrictEquality
                        | BinaryOperator::StrictInequality
                        | BinaryOperator::LessThan
                        | BinaryOperator::LessEqualThan
                        | BinaryOperator::GreaterThan
                        | BinaryOperator::GreaterEqualThan
                        | BinaryOperator::Instanceof
                        | BinaryOperator::In
                ),
                Expression::UnaryExpression(unary) => unary.operator == UnaryOperator::LogicalNot,
                _ => false,
            };
            if logical.operator == LogicalOperator::And && !boolean {
                let mut jsx = HasJsx::default();
                jsx.visit_expression(&logical.left);
                if jsx.0 {
                    self.0 = true;
                }
            }
            oxc_ast_visit::walk::walk_logical_expression(self, logical);
        }
    }
    if input.kind == InputKind::Tsrx {
        return false;
    }
    let allocator = oxc_allocator::Allocator::default();
    let document = solid_kernel::Document::new(&input.source, &input.filename);
    let Ok(module) = solid_syntax::parse(&allocator, &document) else {
        return false;
    };
    let mut find = Find::default();
    find.visit_program(&module.program);
    find.0
}

/// Legacy's dynamic-mode code with `_$createElement2`, `_$createTextNode2`, `_$insertNode2` and
/// `_$setProp2` written without the suffix.
fn unsuffixed(code: &str) -> String {
    const NAMES: [&str; 4] = [
        "_$createElement2",
        "_$createTextNode2",
        "_$insertNode2",
        "_$setProp2",
    ];
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    'scan: while !rest.is_empty() {
        for name in NAMES {
            if let Some(after) = rest.strip_prefix(name)
                && !after
                    .chars()
                    .next()
                    .is_some_and(|c| c == '_' || c == '$' || c.is_alphanumeric())
            {
                out.push_str(&name[..name.len() - 1]);
                rest = after;
                continue 'scan;
            }
        }
        let c = rest.chars().next().expect("not empty");
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

pub struct Finding {
    pub index: u64,
    pub input: Input,
    pub outcome: Result<Vec<Difference>, String>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub iterations: u64,
    pub generated: u64,
    pub mutated: u64,
    /// Inputs the rebuild compiled itself, to templates or component calls, under `jsx/dom` and
    /// `jsx/ssr` (the rest it refused, or they hold no JSX or are compile errors).
    pub rebuilt_dom: u64,
    pub rebuilt_ssr: u64,
    /// Inputs rejected under `jsx/dom` (by the rebuild, or legacy for the modules it refuses).
    pub errors_dom: u64,
    pub comparisons: u64,
    /// Under [`Check::Properties`]: outputs whose code was checked, and span comparisons.
    pub outputs_checked: u64,
    pub spans_compared: u64,
}

/// Runs `config.iterations` iterations; the findings come back in iteration order.
pub fn run(config: &Config<'_>) -> (Stats, Vec<Finding>) {
    let all = all_tasks();
    let dom = all.iter().find(|task| task.name == "jsx/dom").unwrap();
    let ssr = all.iter().find(|task| task.name == "jsx/ssr").unwrap();
    let next = AtomicU64::new(0);
    let findings = Mutex::new(Vec::new());
    let totals = Mutex::new(Stats::default());
    std::thread::scope(|scope| {
        for _ in 0..config.threads.max(1) {
            scope.spawn(|| {
                let mut stats = Stats::default();
                loop {
                    let offset = next.fetch_add(1, Ordering::Relaxed);
                    if offset >= config.iterations {
                        break;
                    }
                    let index = config.start + offset;
                    let input = input(config.seed, index, config.mode, config.seeds);
                    stats.iterations += 1;
                    if input.filename.starts_with("fuzz-") {
                        stats.generated += 1;
                    } else {
                        stats.mutated += 1;
                    }
                    let rebuilt = |task| {
                        catch_unwind(AssertUnwindSafe(|| rebuild_coverage(task, &input)))
                            .ok()
                            .flatten()
                            .is_some_and(|coverage| {
                                matches!(coverage, Coverage::Templates | Coverage::Components)
                            })
                    };
                    stats.rebuilt_dom += u64::from(rebuilt(dom));
                    stats.rebuilt_ssr += u64::from(rebuilt(ssr));
                    stats.comparisons += config
                        .tasks
                        .iter()
                        .filter(|task| task.applies_to(&input))
                        .count() as u64;
                    let mut checked = Checked::default();
                    let outcome = check_counted(config.check, &input, config.tasks, &mut checked);
                    stats.outputs_checked += checked.outputs;
                    stats.spans_compared += checked.spans;
                    if outcome.as_ref().is_ok_and(Vec::is_empty) {
                        let compiled = Rebuilt.run(dom, &input);
                        stats.errors_dom += u64::from(compiled.error.is_some());
                        continue;
                    }
                    findings.lock().unwrap().push(Finding {
                        index,
                        input,
                        outcome,
                    });
                }
                let mut totals = totals.lock().unwrap();
                totals.iterations += stats.iterations;
                totals.generated += stats.generated;
                totals.mutated += stats.mutated;
                totals.rebuilt_dom += stats.rebuilt_dom;
                totals.rebuilt_ssr += stats.rebuilt_ssr;
                totals.errors_dom += stats.errors_dom;
                totals.comparisons += stats.comparisons;
                totals.outputs_checked += stats.outputs_checked;
                totals.spans_compared += stats.spans_compared;
            });
        }
    });
    let mut findings = findings.into_inner().unwrap();
    findings.sort_by_key(|finding| finding.index);
    (totals.into_inner().unwrap(), findings)
}

/// What a finding is about: the panic, or its first (task, field).
fn signature(outcome: &Result<Vec<Difference>, String>) -> Option<(String, &'static str)> {
    match outcome {
        Err(_) => Some(("panic".to_owned(), "panic")),
        Ok(differences) => differences.first().map(|d| (d.task.clone(), d.field)),
    }
}

/// A smaller input with the same finding: whole lines first, then ever smaller character
/// chunks, kept while the first difference stays in the same task and field (or the panic
/// stays). Only the finding's task is rerun.
pub fn minimize(kind: Check, finding: &Finding, tasks: &[Task]) -> Input {
    let Some(want) = signature(&finding.outcome) else {
        return finding.input.clone();
    };
    // A span finding (`spans/<mode>`) is checked alongside `jsx/dom`.
    let task_name = if want.0.starts_with("spans/") {
        "jsx/dom"
    } else {
        want.0.as_str()
    };
    let narrowed: Vec<Task> = all_tasks()
        .into_iter()
        .filter(|task| want.0 == "panic" || task.name == task_name)
        .collect();
    let tasks: &[Task] = if narrowed.is_empty() {
        tasks
    } else {
        &narrowed
    };
    let keeps = |source: &str| {
        let candidate = Input {
            source: source.to_owned(),
            ..finding.input.clone()
        };
        signature(&check(kind, &candidate, tasks)).is_some_and(|got| got == want)
    };
    let mut source = finding.input.source.clone();
    // Lines, then characters, in chunks halved down to one.
    for unit_is_line in [true, false] {
        let mut units: Vec<String> = if unit_is_line {
            source.split_inclusive('\n').map(str::to_owned).collect()
        } else {
            source.chars().map(String::from).collect()
        };
        let mut chunk = (units.len() / 2).max(1);
        loop {
            let mut start = 0;
            let mut removed = false;
            while start < units.len() {
                let end = (start + chunk).min(units.len());
                let candidate: String = units[..start].concat() + &units[end..].concat();
                if keeps(&candidate) {
                    units.drain(start..end);
                    removed = true;
                } else {
                    start = end;
                }
            }
            if chunk == 1 && !removed {
                break;
            }
            if !removed {
                chunk = (chunk / 2).max(1);
            }
            // Large inputs: cap the character pass.
            if !unit_is_line && units.len() > 4_000 {
                break;
            }
        }
        source = units.concat();
    }
    Input {
        source,
        ..finding.input.clone()
    }
}
