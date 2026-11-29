//! `solid-diff`: compare compilers over every input and task.
//!
//! ```sh
//! solid-diff [--filter <path text>] [--task <prefix>] [--show <n>]   # legacy vs rebuilt, in-process
//! solid-diff --record <file>                                         # snapshot this build's outputs
//! solid-diff --against <file>                                        # compare this build with a snapshot
//! solid-diff --dump <task> <path>                                    # print one outcome
//! ```
//!
//! Exits 1 when anything differs. The in-process comparison runs every task through legacy and
//! through the rebuild (ported exports rebuilt, the others legacy).

use std::collections::BTreeMap;
use std::process::ExitCode;

use solid_diff::{Compiler, Legacy, Rebuilt, all_tasks, compare, inputs, snapshot};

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

    if args.iter().any(|arg| arg == "--facts") {
        let started = std::time::Instant::now();
        let report = solid_diff::facts::compare_facts(&inputs, threads);
        println!(
            "facts: {} inputs, {} questions: {} agreed, {} agreed without the marker, {} disagreed, {} unanswered, {} about rewritten nodes ({:.1}s)",
            report.inputs,
            report.questions,
            report.agreed,
            report.agreed_without_marker,
            report.disagreed.len(),
            report.unanswered.len(),
            report.rewritten.len(),
            started.elapsed().as_secs_f64()
        );
        for (label, list) in [
            ("disagreed", &report.disagreed),
            ("unanswered", &report.unanswered),
            ("rewritten", &report.rewritten),
        ] {
            for m in list.iter().take(show) {
                println!(
                    "  {label} {} {}:{}-{} tags={} legacy={} new={:?}  `{}`",
                    m.mode,
                    m.input,
                    m.span.0,
                    m.span.1,
                    m.check_tags,
                    m.legacy,
                    m.new,
                    m.text.replace('\n', " ")
                );
            }
        }
        let mut groups: BTreeMap<String, (usize, String)> = BTreeMap::new();
        for m in &report.rewritten {
            let key = format!("{:?} asked at {:?}", m.kinds.0, m.kinds.1.first());
            let entry = groups.entry(key).or_insert((0, m.text.replace('\n', " ")));
            entry.0 += 1;
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_key(|group| std::cmp::Reverse(group.1.0));
        for (key, (count, example)) in groups {
            println!(
                "  {count:>6} rewritten: {key}  e.g. `{}`",
                example.chars().take(70).collect::<String>()
            );
        }
        return if report.disagreed.is_empty() && report.unanswered.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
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
    let report = compare(&Legacy, &Rebuilt, &inputs, &tasks, threads);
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
