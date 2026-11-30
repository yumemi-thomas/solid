//! `solid-diff`: run the compiler over every input and task, and compare it with a snapshot.
//!
//! ```sh
//! solid-diff [--filter <path text>] [--task <prefix>] [--show <n>]   # against the default snapshots
//! solid-diff --record [<file>]                                       # snapshot the outcomes
//! solid-diff --against [<file>]                                      # compare with a snapshot
//! solid-diff --dump <task> <path>                                    # print one outcome
//! solid-diff --record|--against|--dump … --canonical                 # the same, on canonical outcomes (numbering taken out)
//! solid-diff --coverage                                              # inputs compiled to templates or components, per task
//! solid-diff --try <file> [--task <prefix>]                          # one file's outcome, per DOM task (every task of the prefix)
//! solid-diff --passes [--time]                                       # `transform` with `passes` against the Vite chain it replaces
//! ```
//!
//! Without a file, `--record` and `--against` use the default snapshots: the committed
//! `crates/solid_diff/snapshot.tsv` for the in-repo inputs and `corpus/.cache/snapshot.tsv` for
//! the fetched corpus. Snapshot keys are paths relative to the repository root, and the working
//! directory is `/` (what a relative `filename` and `source-names/cwd-root` resolve against), so
//! a snapshot holds in every checkout.
//!
//! `--inputs-from <file>` keeps only the inputs whose paths the file lists, one per line;
//! `--list` prints the paths of the inputs `jsx/dom` applies to.
//!
//! With no mode flag, the compiler is compared with the default snapshots (the corpus only when
//! it is fetched and has a snapshot).
//!
//! `--canonical` compares outcomes in canonical form (`solid_diff::canonical`): generated names
//! renamed by first use, the hoisted declarations, bare `var` lists and delegated events sorted,
//! source maps as a multiset of mappings. Two builds that differ only in numbering agree. A
//! snapshot recorded with `--canonical` starts with `# canonical`, and `--against` compares
//! only a canonical run with a canonical snapshot.
//!
//! Exits 1 when anything moved.

use std::collections::BTreeMap;
use std::process::ExitCode;

use solid_diff::{Canonicalized, Compiler, Rebuilt, all_tasks, coverage, inputs, snapshot};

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
    let canonical = args.iter().any(|arg| arg == "--canonical");
    // Source names and server-function ids resolve a relative `filename` (and
    // `source-names/cwd-root` its root) against the working directory: pin it to `/`, so an
    // outcome is the same wherever the harness starts and in every checkout. File arguments
    // resolve against the directory it started in.
    let started_in = std::env::current_dir().expect("the working directory");
    let file_arg = |file: &str| started_in.join(file).display().to_string();
    std::env::set_current_dir("/").expect("enter /");

    let mut inputs = inputs::discover();
    if let Some(filter) = &filter {
        inputs.retain(|input| input.path.to_string_lossy().contains(filter.as_str()));
    }
    if let Some(list) = value("--inputs-from") {
        let list = std::fs::read_to_string(file_arg(&list)).expect("read the input list");
        let paths: std::collections::HashSet<&str> = list.lines().collect();
        inputs.retain(|input| paths.contains(input.path.to_string_lossy().as_ref()));
    }
    let mut tasks = all_tasks();
    if let Some(prefix) = &task_prefix {
        tasks.retain(|task| task.name.starts_with(prefix.as_str()));
    }

    if args.iter().any(|arg| arg == "--list") {
        let task = tasks
            .iter()
            .find(|task| task.name == "jsx/dom")
            .expect("the jsx/dom task");
        for input in inputs.iter().filter(|input| task.applies_to(input)) {
            println!("{}", input.path.display());
        }
        return ExitCode::SUCCESS;
    }

    if let Some(path) = value("--try").map(|path| file_arg(&path)) {
        // One file outside the discovered inputs: its outcome for each transform task.
        let source = std::fs::read_to_string(&path).expect("read the file");
        let filename = std::path::Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let input = solid_diff::Input {
            path: path.clone().into(),
            kind: solid_diff::InputKind::of(&filename),
            filename,
            source,
        };
        for task in tasks.iter().filter(|task| {
            matches!(task.kind, solid_diff::tasks::TaskKind::Transform(_))
                && (task_prefix.is_some() || task.name.starts_with("jsx/dom"))
        }) {
            let outcome = Rebuilt.run(task, &input);
            println!("== {}\n{}", task.name, outcome.code);
            if let Some(error) = &outcome.error {
                println!("--- error\n{error}");
            }
        }
        return ExitCode::SUCCESS;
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
        let outcome = Rebuilt.run(task, input);
        let outcome = if canonical {
            solid_diff::canonical(&outcome, &input.filename)
        } else {
            outcome
        };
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

    if args.iter().any(|arg| arg == "--passes") {
        return passes(&inputs, show, args.iter().any(|arg| arg == "--time"));
    }

    if args.iter().any(|arg| arg == "--coverage") {
        println!("`transform`: inputs compiled to templates or component calls, per task");
        println!(
            "{:<36} {:>7} {:>9} {:>10} {:>11}",
            "task", "inputs", "templates", "components", "neither"
        );
        for (task, total, templates, components, plain) in coverage(&inputs, &tasks, threads) {
            println!("{task:<36} {total:>7} {templates:>9} {components:>10} {plain:>11}");
        }
        return ExitCode::SUCCESS;
    }

    let filtered =
        filter.is_some() || task_prefix.is_some() || args.iter().any(|a| a == "--inputs-from");
    // `--record` / `--against` with no file use the default snapshots: the committed one for
    // the in-repo inputs and the cache's for the corpus.
    let snapshot_files = |flag: &str| -> Option<Vec<(String, Vec<solid_diff::Input>)>> {
        let i = args.iter().position(|arg| arg == flag)?;
        Some(
            match args.get(i + 1).filter(|next| !next.starts_with("--")) {
                Some(file) => vec![(file_arg(file), inputs.clone())],
                None => {
                    let (corpus, repo): (Vec<_>, Vec<_>) = inputs
                        .iter()
                        .cloned()
                        .partition(solid_diff::Input::in_corpus);
                    let mut files = vec![(snapshot::repo_file().display().to_string(), repo)];
                    if !corpus.is_empty() {
                        files.push((snapshot::corpus_file().display().to_string(), corpus));
                    }
                    files
                }
            },
        )
    };

    // The compiler a snapshot records or is compared with.
    let subject: &dyn Compiler = if canonical {
        &Canonicalized(&Rebuilt)
    } else {
        &Rebuilt
    };

    if let Some(files) = snapshot_files("--record") {
        if filtered
            && args
                .iter()
                .position(|a| a == "--record")
                .and_then(|i| args.get(i + 1))
                .is_none_or(|next| next.starts_with("--"))
        {
            eprintln!(
                "--record without a file writes the default snapshots, which a filter would cut short"
            );
            return ExitCode::from(2);
        }
        for (file, inputs) in files {
            let mut text = snapshot::record(subject, &inputs, &tasks, threads);
            if canonical {
                text.insert_str(0, snapshot::CANONICAL_HEADER);
            }
            std::fs::write(&file, &text).expect("write snapshot");
            println!(
                "recorded {} outcomes of {} to {file}",
                text.lines().filter(|line| !line.starts_with('#')).count(),
                subject.name()
            );
        }
        return ExitCode::SUCCESS;
    }

    if let Some(files) = snapshot_files("--against") {
        let mut failed = false;
        for (file, inputs) in files {
            failed |= !against(
                subject, canonical, &file, &inputs, &tasks, filtered, threads, show,
            );
        }
        return if failed {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }

    // The default snapshots, the corpus's when it is fetched and recorded.
    let started = std::time::Instant::now();
    let (corpus, repo): (Vec<_>, Vec<_>) = inputs
        .iter()
        .cloned()
        .partition(solid_diff::Input::in_corpus);
    let mut passed = against(
        subject,
        canonical,
        &snapshot::repo_file().display().to_string(),
        &repo,
        &tasks,
        filtered,
        threads,
        show,
    );
    let corpus_file = snapshot::corpus_file();
    if corpus.is_empty() {
        // No corpus fetched: nothing to compare.
    } else if corpus_file.exists() {
        passed &= against(
            subject,
            canonical,
            &corpus_file.display().to_string(),
            &corpus,
            &tasks,
            filtered,
            threads,
            show,
        );
    } else {
        println!(
            "no corpus snapshot at {} (--record writes it): the corpus is not compared",
            corpus_file.display()
        );
    }
    println!("({:.1}s)", started.elapsed().as_secs_f64());
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Records `subject` over `inputs` and compares it with the snapshot in `file`, cut to what was
/// recorded when the run is `filtered`. Whether nothing moved. A `canonical` run compares only
/// with a canonical snapshot, and a plain run only with a plain one.
#[allow(clippy::too_many_arguments)]
fn against(
    subject: &dyn Compiler,
    canonical: bool,
    file: &str,
    inputs: &[solid_diff::Input],
    tasks: &[solid_diff::Task],
    filtered: bool,
    threads: usize,
    show: usize,
) -> bool {
    let Ok(mut before) = std::fs::read_to_string(file) else {
        eprintln!("no snapshot at {file} (--record writes it)");
        return false;
    };
    if snapshot::is_canonical(&before) != canonical {
        eprintln!(
            "{file} is {}a canonical snapshot: compare it {} --canonical",
            if canonical { "not " } else { "" },
            if canonical { "without" } else { "with" }
        );
        return false;
    }
    let after = snapshot::record(subject, inputs, tasks, threads);
    if filtered {
        before = snapshot::restrict(&before, &after);
    }
    let moved = snapshot::compare(&before, &after);
    report_moved(file, subject.name(), &moved, after.lines().count(), show);
    moved.is_empty()
}

/// What moved against one snapshot, per task and field, with a few examples.
fn report_moved(
    file: &str,
    subject: &str,
    moved: &[snapshot::Moved],
    outcomes: usize,
    show: usize,
) {
    let mut by_task: BTreeMap<(&str, String), usize> = BTreeMap::new();
    for entry in moved {
        *by_task
            .entry((entry.task.as_str(), entry.fields.join("+")))
            .or_default() += 1;
    }
    let file = file
        .strip_prefix(&format!("{}/", solid_diff::repo_dir().display()))
        .unwrap_or(file);
    println!(
        "{subject} against {file}: {} of {outcomes} outcomes moved",
        moved.len()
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

/// `transform` with `passes` (lazy and, on the client, refresh) against the three calls the Vite
/// plugin chains, on every input the `vite/*` tasks take (see `solid_diff::passes`). With
/// `--time`, the best of 5 single-threaded runs of each.
fn passes(inputs: &[solid_diff::Input], show: usize, time: bool) -> ExitCode {
    use solid_diff::passes::{Verdict, compare};
    use solid_diff::tasks::{vite_chain_composed, vite_one_call};
    let applicable: Vec<_> = inputs
        .iter()
        .filter(|input| input.kind != solid_diff::InputKind::Script)
        .collect();
    let mut failed = false;
    for ssr in [false, true] {
        let name = if ssr { "vite/ssr" } else { "vite/client-dev" };
        let mut verdicts: BTreeMap<Verdict, usize> = BTreeMap::new();
        let mut near = solid_diff::passes::MapAgreement::default();
        let mut shown = 0;
        for input in &applicable {
            let compared = compare(input, ssr);
            *verdicts.entry(compared.verdict).or_default() += 1;
            if compared.verdict == Verdict::NearPositions
                && let (Some(a), Some(b)) = (&compared.chained.outcome.map, &compared.single.map)
                && let Some(agreement) = solid_diff::passes::map_agreement(a, b)
            {
                near.positions += agreement.positions;
                near.other_column += agreement.other_column;
                near.next_line += agreement.next_line;
            }
            if !compared.verdict.explained() && shown < show {
                shown += 1;
                println!("  {} differs: {:?}", input.path.display(), compared.verdict);
                let (a, b) = first_line_diff(&compared.chained.outcome.code, &compared.single.code);
                println!("    chained:  {a}\n    one call: {b}");
            }
        }
        failed |= verdicts.keys().any(|verdict| !verdict.explained());
        println!("{name}: {} inputs", applicable.len());
        for (verdict, count) in &verdicts {
            println!("  {count:>5}  {verdict:?}");
        }
        if near.positions > 0 {
            println!(
                "         NearPositions: of {} positions, {} on another column of the same line, {} on the next line",
                near.positions, near.other_column, near.next_line
            );
        }
        if time {
            // The three calls as the plugin makes them (the bundler composes their maps
            // later), with their maps composed here, and the one call: interleaved in each
            // round, so a load change on the machine reaches all three.
            let task = solid_diff::all_tasks()
                .into_iter()
                .find(|task| task.name == name)
                .expect("the vite task");
            let run = |variant: usize, input: &solid_diff::Input| match variant {
                0 => drop(std::hint::black_box(solid_diff::Rebuilt.run(&task, input))),
                1 => drop(std::hint::black_box(vite_chain_composed(input, ssr))),
                _ => drop(std::hint::black_box(vite_one_call(input, ssr))),
            };
            let mut best = [f64::INFINITY; 3];
            for _ in 0..5 {
                for (variant, best) in best.iter_mut().enumerate() {
                    let started = std::time::Instant::now();
                    for input in &applicable {
                        run(variant, input);
                    }
                    *best = best.min(started.elapsed().as_secs_f64() * 1e3);
                }
            }
            let [chained, composed, single] = best;
            println!(
                "  best of 5: single {single:.1} ms vs chained {chained:.1} ms ({:+.1}%); chained with maps composed {composed:.1} ms",
                (single / chained - 1.0) * 100.0
            );
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
