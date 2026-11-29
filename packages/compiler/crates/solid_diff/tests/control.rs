//! Positive controls: the harness must report a difference when one exists, in every field.

use solid_diff::{Compiler, Input, InputKind, Legacy, Outcome, Task, all_tasks, compare};

/// The legacy compiler with one planted change.
struct Mutant(fn(&Task, &mut Outcome));

impl Compiler for Mutant {
    fn name(&self) -> &'static str {
        "mutant"
    }

    fn run(&self, task: &Task, input: &Input) -> Outcome {
        let mut outcome = Legacy.run(task, input);
        (self.0)(task, &mut outcome);
        outcome
    }
}

fn inputs() -> Vec<Input> {
    vec![
        Input {
            path: "control/app.tsx".into(),
            filename: "app.tsx".into(),
            source: r#"
                "use server";
                import { lazy } from "solid-js";
                const Page = lazy(() => import("./page"));
                export async function save(x: number) { "use server"; return x; }
                export default function App(props: { n: number }) {
                  return <div class={props.n > 1 ? "a" : "b"} onClick={() => save(1)}><Page />{props.n}</div>;
                }
            "#
            .into(),
            kind: InputKind::Jsx,
        },
    ]
}

fn differences(mutant: Mutant) -> Vec<(String, &'static str)> {
    compare(&Legacy, &mutant, &inputs(), &all_tasks(), 1)
        .differences
        .into_iter()
        .map(|d| (d.task, d.field))
        .collect()
}

#[test]
fn identical_compilers_agree() {
    let report = compare(&Legacy, &Legacy, &inputs(), &all_tasks(), 2);
    assert!(
        report.comparisons > 40,
        "too few comparisons: {}",
        report.comparisons
    );
    assert!(report.differences.is_empty(), "{:?}", report.differences);
}

#[test]
fn a_code_change_in_one_task_is_reported_for_that_task_only() {
    let found = differences(Mutant(|task, out| {
        if task.name == "jsx/ssr" {
            out.code.push(' ');
        }
    }));
    assert_eq!(found, vec![("jsx/ssr".to_owned(), "code")]);
}

#[test]
fn every_field_is_compared() {
    let found = differences(Mutant(|task, out| match task.name.as_str() {
        "jsx/dom/source-map" => out.map = Some("{}".into()),
        "lazy" => out.css = Some("x".into()),
        "refresh/vite" => out.css_hash = Some("x".into()),
        "server-fn/server" => out.meta = Some("valid=false".into()),
        "jsx/dom" => out.error = Some("boom".into()),
        _ => {}
    }));
    let fields: Vec<_> = found.iter().map(|(_, field)| *field).collect();
    for field in ["map", "css", "css_hash", "meta", "error"] {
        assert!(fields.contains(&field), "{field} not compared: {found:?}");
    }
}

#[test]
fn every_task_applies_to_some_input() {
    let inputs = solid_diff::inputs::discover();
    for task in all_tasks() {
        assert!(
            inputs.iter().any(|input| task.applies_to(input)),
            "{} applies to no input",
            task.name
        );
    }
}

/// The rebuilt `lazy` export is exercised: it rewrites real inputs, and agrees with legacy on them.
#[test]
fn rebuilt_lazy_rewrites_real_inputs() {
    let inputs = solid_diff::inputs::discover();
    let task = all_tasks().into_iter().find(|t| t.name == "lazy").unwrap();
    let rewritten: Vec<_> = inputs
        .iter()
        .filter(|input| task.applies_to(input))
        .filter(|input| solid_diff::Rebuilt.run(&task, input).code != input.source)
        .collect();
    assert!(
        rewritten.len() >= 15,
        "only {} inputs rewritten",
        rewritten.len()
    );
    for input in rewritten {
        assert_eq!(
            solid_diff::Rebuilt.run(&task, input),
            Legacy.run(&task, input)
        );
    }
}
