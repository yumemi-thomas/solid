//! `solid-diff`: compare two compilers over every input and task.
//!
//! ```sh
//! cargo run -p solid_diff --release -- [--filter <path text>] [--task <prefix>] [--show <n>]
//! ```
//!
//! Exits 1 when any output differs. Until a rebuilt export exists, both sides are the legacy
//! compiler, which checks that the harness itself is deterministic.

use std::process::ExitCode;

use solid_diff::{Legacy, all_tasks, compare, inputs};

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

    let mut inputs = inputs::discover();
    if let Some(filter) = &filter {
        inputs.retain(|input| input.path.to_string_lossy().contains(filter.as_str()));
    }
    let mut tasks = all_tasks();
    if let Some(prefix) = &task_prefix {
        tasks.retain(|task| task.name.starts_with(prefix.as_str()));
    }
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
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
        println!(
            "\n{} [{}] {}\n  expected: {}\n  actual:   {}",
            difference.task,
            difference.field,
            difference.input.display(),
            first_line_diff(&difference.expected, &difference.actual).0,
            first_line_diff(&difference.expected, &difference.actual).1,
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
