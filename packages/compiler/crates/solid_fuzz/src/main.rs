//! `solid-fuzz`: generate and mutate JSX modules, and check the properties of every outcome on
//! each (`--legacy`: compare the rebuild with legacy instead, while legacy is in the tree).
//!
//! ```sh
//! solid-fuzz [--seed <n>] [--iterations <n>] [--start <n>] [--threads <n>]
//!            [--mode gen|mutate|both] [--all-tasks] [--legacy] [--out <dir>] [--no-minimize]
//! solid-fuzz --seed <n> --start <i> --iterations 1 --print    # replay one input
//! ```
//!
//! Each finding (a violated property or a difference, or a panic) is shrunk and written to
//! `--out` (default `target/solid-fuzz`) as `<seed>-<index>.<ext>`, with the first difference's
//! two sides in full as `<seed>-<index>.<ext>.expected` and `.actual`. Exits 1 on any finding.

use std::process::ExitCode;

use solid_fuzz::{Check, Config, Mode, all_tasks_or_gate, input, minimize, run, seeds};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let number = |text: String| {
        text.strip_prefix("0x")
            .map(|hex| u64::from_str_radix(hex, 16))
            .unwrap_or_else(|| text.parse())
            .expect("a number")
    };
    let seed = value("--seed").map_or(0x5eed, number);
    let start = value("--start").map_or(0, number);
    let iterations = value("--iterations").map_or(1_000, number);
    let threads = value("--threads")
        .map(|n| n.parse().expect("a thread count"))
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, usize::from));
    let mode = match value("--mode").as_deref() {
        None | Some("both") => Mode::Both,
        Some("gen") => Mode::Generate,
        Some("mutate") => Mode::Mutate,
        Some(other) => panic!("unknown mode {other:?}"),
    };
    let out = value("--out").map_or_else(
        || solid_diff::compiler_dir().join("target/solid-fuzz"),
        Into::into,
    );
    let tasks = all_tasks_or_gate(flag("--all-tasks"));
    let check = if flag("--legacy") {
        Check::Legacy
    } else {
        Check::Properties
    };
    let seeds = seeds();

    if flag("--print") {
        for index in start..start + iterations {
            let input = input(seed, index, mode, &seeds);
            println!("// {} ({})\n{}", index, input.filename, input.source);
        }
        return ExitCode::SUCCESS;
    }

    // A panic is a finding: report it, not the default hook's backtrace.
    std::panic::set_hook(Box::new(|_| {}));
    let started = std::time::Instant::now();
    let config = Config {
        seed,
        check,
        start,
        iterations,
        threads,
        mode,
        tasks: &tasks,
        seeds: &seeds,
    };
    let (stats, findings) = run(&config);
    println!(
        "seed {seed:#x}, iterations {start}..{}, {check:?}: {} generated, {} mutated, {} task runs; the rebuild compiled {} to templates or components under jsx/dom and {} under jsx/ssr; {} rejected under jsx/dom; {} outputs checked, {} span comparisons; {} findings in {:.1}s",
        start + iterations,
        stats.generated,
        stats.mutated,
        stats.comparisons,
        stats.rebuilt_dom,
        stats.rebuilt_ssr,
        stats.errors_dom,
        stats.outputs_checked,
        stats.spans_compared,
        findings.len(),
        started.elapsed().as_secs_f64()
    );
    if findings.is_empty() {
        return ExitCode::SUCCESS;
    }
    std::fs::create_dir_all(&out).expect("create the output directory");
    for finding in &findings {
        let small = if flag("--no-minimize") {
            finding.input.clone()
        } else {
            minimize(check, finding, &tasks)
        };
        let extension = small.filename.rsplit('.').next().unwrap_or("tsx");
        let path = out.join(format!("{seed:x}-{}.{extension}", finding.index));
        std::fs::write(&path, &small.source).expect("write the finding");
        match &finding.outcome {
            Err(panic) => println!(
                "\n#{} panicked: {panic}\n  {}",
                finding.index,
                path.display()
            ),
            Ok(differences) => {
                let first = &differences[0];
                // The whole of the first difference, beside the input.
                for (side, text) in [("expected", &first.expected), ("actual", &first.actual)] {
                    std::fs::write(path.with_extension(format!("{extension}.{side}")), text)
                        .expect("write the finding");
                }
                println!(
                    "\n#{} {} [{}] ({} differences)\n  {}\n  expected: {}\n  actual:   {}",
                    finding.index,
                    first.task,
                    first.field,
                    differences.len(),
                    path.display(),
                    first.expected.lines().next().unwrap_or(""),
                    first.actual.lines().next().unwrap_or("")
                );
            }
        }
    }
    ExitCode::FAILURE
}
