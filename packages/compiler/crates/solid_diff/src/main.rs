//! `solid-diff`: compare compilers over every input and task.
//!
//! ```sh
//! solid-diff [--filter <path text>] [--task <prefix>] [--show <n>]   # legacy vs rebuilt, in-process
//! solid-diff --record <file>                                         # snapshot this build's outputs
//! solid-diff --against <file>                                        # compare this build with a snapshot
//! solid-diff --dump <task> <path>                                    # print one outcome
//! ```
//!
//! Exits 1 when anything differs. Until a rebuilt export exists, the in-process comparison runs
//! legacy against itself, which checks that the harness is deterministic.

use std::collections::BTreeMap;
use std::process::ExitCode;

use solid_diff::{Compiler, Legacy, all_tasks, compare, inputs, snapshot};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let filter = value("--filter");
    let task_prefix = value("--task");
    let show: usize = value("--show").and_then(|n| n.parse().ok()).unwrap_or(10);
    let threads = std::thread::available_parallelism().map_or(4, usize::from);

    let mut inputs = inputs::discover();
    if let Some(filter) = &filter {
        inputs.retain(|input| input.path.to_string_lossy().contains(filter.as_str()));
    }
    let mut tasks = all_tasks();
    if let Some(prefix) = &task_prefix {
        tasks.retain(|task| task.name.starts_with(prefix.as_str()));
    }

    if let Some(i) = args.iter().position(|arg| arg == "--dump") {
        let (Some(task), Some(path)) = (args.get(i + 1), args.get(i + 2)) else {
            eprintln!("usage: --dump <task> <path>");
            return ExitCode::from(2);
        };
        let task = tasks
            .iter()
            .find(|t| &t.name == task)
            .expect("unknown task");
        let input = inputs
            .iter()
            .find(|input| input.path.to_string_lossy() == path.as_str())
            .expect("unknown input path");
        let outcome = Legacy.run(task, input);
        println!("{}", outcome.code);
        for (name, value) in [
            ("map", &outcome.map),
            ("css", &outcome.css),
            ("css_hash", &outcome.css_hash),
            ("meta", &outcome.meta),
            ("error", &outcome.error),
        ] {
            if let Some(value) = value {
                println!("--- {name}\n{value}");
            }
        }
        return ExitCode::SUCCESS;
    }

    if let Some(file) = value("--record") {
        let text = snapshot::record(&Legacy, &inputs, &tasks, threads);
        std::fs::write(&file, &text).expect("write snapshot");
        println!("recorded {} outcomes to {file}", text.lines().count());
        return ExitCode::SUCCESS;
    }

    if let Some(file) = value("--against") {
        let before = std::fs::read_to_string(&file).expect("read snapshot");
        let after = snapshot::record(&Legacy, &inputs, &tasks, threads);
        let moved = snapshot::compare(&before, &after);
        let mut by_task: BTreeMap<(&str, String), usize> = BTreeMap::new();
        for entry in &moved {
            *by_task
                .entry((entry.task.as_str(), entry.fields.join("+")))
                .or_default() += 1;
        }
        println!(
            "{} of {} outcomes moved",
            moved.len(),
            after.lines().count()
        );
        for ((task, fields), count) in &by_task {
            println!("  {count:>6}  {task} [{fields}]");
        }
        for entry in moved.iter().take(show) {
            println!(
                "  e.g. {} [{}] {}",
                entry.task,
                entry.fields.join("+"),
                entry.path
            );
        }
        return if moved.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    let started = std::time::Instant::now();
    let report = compare(&Legacy, &Legacy, &inputs, &tasks, threads);
    println!(
        "{} inputs × {} tasks: {} comparisons ({} agreed errors), {} differences in {:.1}s",
        report.inputs,
        tasks.len(),
        report.comparisons,
        report.errors_agreed,
        report.differences.len(),
        started.elapsed().as_secs_f64()
    );
    for difference in report.differences.iter().take(show) {
        let (expected, actual) = first_line_diff(&difference.expected, &difference.actual);
        println!(
            "\n{} [{}] {}\n  expected: {expected}\n  actual:   {actual}",
            difference.task,
            difference.field,
            difference.input.display(),
        );
    }
    if report.differences.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The first line where the two texts differ, for a compact report.
fn first_line_diff(a: &str, b: &str) -> (String, String) {
    let mut left = a.lines();
    let mut right = b.lines();
    let mut line = 1;
    loop {
        match (left.next(), right.next()) {
            (Some(x), Some(y)) if x == y => line += 1,
            (x, y) => {
                return (
                    format!("line {line}: {}", x.unwrap_or("<end>")),
                    format!("line {line}: {}", y.unwrap_or("<end>")),
                );
            }
        }
    }
}
