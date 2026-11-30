//! `solid-diff`: compare compilers over every input and task.
//!
//! ```sh
//! solid-diff [--filter <path text>] [--task <prefix>] [--show <n>]   # the rebuild against the default snapshots
//! solid-diff --legacy [--filter …]                                   # legacy vs rebuilt, in-process
//! solid-diff --record [<file>] [--legacy]                            # snapshot the rebuild's (legacy's) outputs
//! solid-diff --against [<file>] [--legacy]                           # compare the rebuild (legacy) with a snapshot
//! solid-diff --dump <task> <path> [--legacy]                         # print one outcome of the rebuild (legacy)
//! solid-diff --record|--against|--legacy|--dump … --canonical        # the same, on canonical outcomes (numbering taken out)
//! solid-diff --coverage [--why]                                      # inputs the rebuilt `transform` compiles, per task, and why `jsx/dom`, `jsx/ssr`, `jsx/ssr/hoist-props-off`, `jsx/universal` and `jsx/dynamic` fall back
//! solid-diff --bench [--task <prefix>] [--plain]                      # time rebuilt vs legacy `transform` where the rebuild compiles
//! solid-diff --try <file> [--task <prefix>]                          # legacy's output and the rebuild's verdict, per DOM task
//! solid-diff --passes [--time]                                     # `transform` with `passes` against the Vite chain it replaces
//! solid-diff --errors                                                # errors by kind: raised by the rebuild, or left to legacy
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
//! With no mode flag, the rebuild is compared with the default snapshots; without a corpus
//! snapshot (a fresh checkout), the corpus inputs are compared with legacy in-process instead.
//! `--legacy` is the in-process comparison for every input: each task through legacy and
//! through the rebuild as the host routes it (refused modules fall back to legacy). It goes
//! with legacy.
//!
//! `--canonical` compares outcomes in canonical form (`solid_diff::canonical`): generated names
//! renamed by first use, the hoisted declarations, bare `var` lists and delegated events sorted,
//! source maps as a multiset of mappings. Two builds that differ only in numbering agree. A
//! snapshot recorded with `--canonical` starts with `# canonical`, and `--against` compares
//! only a canonical run with a canonical snapshot.
//!
//! Exits 1 when anything differs or moved.

use std::collections::BTreeMap;
use std::process::ExitCode;

use solid_diff::{
    Canonicalized, Compiler, Legacy, Rebuilt, all_tasks, compare, coverage, inputs, snapshot,
};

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
        // One file outside the discovered inputs: legacy's output, then whether the rebuild
        // compiles it and agrees, for each transform task.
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
        let mut failed = false;
        let mut first = true;
        for task in tasks.iter().filter(|task| {
            matches!(task.kind, solid_diff::tasks::TaskKind::Transform(_))
                && (task_prefix.is_some() || task.name.starts_with("jsx/dom"))
        }) {
            let legacy = Legacy.run(task, &input);
            let rebuilt = Rebuilt.run(task, &input);
            let coverage = solid_diff::rebuild_coverage(task, &input);
            let verdict = match coverage {
                Some(solid_diff::Coverage::Fallback(reason)) => format!("fallback: {reason}"),
                _ if legacy == rebuilt => "rebuilt, same".to_owned(),
                _ => {
                    failed = true;
                    "rebuilt, DIFFERENT".to_owned()
                }
            };
            println!("== {} ({verdict})", task.name);
            if std::mem::take(&mut first) || legacy != rebuilt {
                println!("{}", legacy.code);
                if let Some(error) = &legacy.error {
                    println!("--- legacy error\n{error}");
                }
                if legacy != rebuilt {
                    println!("--- rebuilt\n{}", rebuilt.code);
                    if let Some(error) = &rebuilt.error {
                        println!("--- rebuilt error\n{error}");
                    }
                    if legacy.map != rebuilt.map {
                        println!("--- maps differ");
                    }
                }
            }
        }
        return if failed {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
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
        let outcome = if args.iter().any(|arg| arg == "--legacy") {
            Legacy.run(task, input)
        } else {
            Rebuilt.run(task, input)
        };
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

    if args.iter().any(|arg| arg == "--facts") {
        let started = std::time::Instant::now();
        let report = solid_diff::facts::compare_facts(&inputs, threads);
        println!(
            "facts: {} inputs, {} questions: {} agreed, {} agreed without the marker, {} disagreed, {} unanswered; about rewritten nodes: {} answered by the plan, {} disagreed, {} other ({:.1}s)",
            report.inputs,
            report.questions,
            report.agreed,
            report.agreed_without_marker,
            report.disagreed.len(),
            report.unanswered.len(),
            report.planned,
            report.planned_disagreed.len(),
            report.rewritten.len(),
            started.elapsed().as_secs_f64()
        );
        println!(
            "static values (dom, ssr, universal, dynamic): {} read in JSX: {} agreed ({} in ssr), {} unknown to the fact (refused), {} disagreed, {} unanswered; {} at identifiers legacy generated",
            report.values,
            report.values_agreed,
            report.values_agreed_ssr,
            report.values_unknown,
            report.values_disagreed.len(),
            report.values_unanswered.len(),
            report.values_generated
        );
        println!(
            "hoisted props (ssr, ssr-hydratable): {} objects considered: {} agreed ({} hoisted, {} temps moved), {} kept where no getter is written (not walked), {} disagreed, {} unanswered; {} modules the rebuild refuses",
            report.props,
            report.props_agreed,
            report.props_hoisted,
            report.props_temps,
            report.props_unwalked,
            report.props_disagreed.len(),
            report.props_unanswered.len(),
            report.props_refused
        );
        for (label, list) in [
            ("props disagreed", &report.props_disagreed),
            ("props unanswered", &report.props_unanswered),
        ] {
            for m in list.iter().take(show) {
                println!(
                    "  {label} {}:{}-{} legacy={:?} new={:?}",
                    m.input, m.span.0, m.span.1, m.legacy, m.new
                );
            }
        }
        for (label, list) in [
            ("value disagreed", &report.values_disagreed),
            ("value unanswered", &report.values_unanswered),
        ] {
            for m in list.iter().take(show) {
                println!(
                    "  {label} {} {}:{}-{} legacy={} new={}  `{}`",
                    m.mode, m.input, m.span.0, m.span.1, m.legacy, m.new, m.text
                );
            }
        }
        for (label, list) in [
            ("disagreed", &report.disagreed),
            ("unanswered", &report.unanswered),
            ("plan disagreed", &report.planned_disagreed),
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
        return if report.disagreed.is_empty()
            && report.unanswered.is_empty()
            && report.planned_disagreed.is_empty()
            && report.values_disagreed.is_empty()
            && report.values_unanswered.is_empty()
            && report.props_disagreed.is_empty()
            && report.props_unanswered.is_empty()
        {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if args.iter().any(|arg| arg == "--errors") {
        let report = solid_diff::errors::error_parity(&inputs, &tasks, threads);
        println!(
            "errors: {} raised by the rebuild and equal to legacy's, {} left to legacy (refused modules, the typecheck projection), {} different",
            report.rebuilt(),
            report.fallback(),
            report.differed()
        );
        println!(
            "{:>7} {:>8} {:>6}  kind (task families) e.g.",
            "rebuilt", "fallback", "differ"
        );
        let mut classes: Vec<_> = report.classes.iter().collect();
        classes.sort_by_key(|(_, class)| std::cmp::Reverse((class.rebuilt, class.fallback)));
        for (kind, class) in classes {
            println!(
                "{:>7} {:>8} {:>6}  {kind} ({})  e.g. {}",
                class.rebuilt,
                class.fallback,
                class.differed,
                class.families.join(","),
                class.example.chars().take(100).collect::<String>()
            );
        }
        return if report.differed() == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if args.iter().any(|arg| arg == "--passes") {
        return passes(&inputs, show, args.iter().any(|arg| arg == "--time"));
    }

    if args.iter().any(|arg| arg == "--bench") {
        let task = tasks
            .iter()
            .find(|t| {
                t.name
                    .starts_with(task_prefix.as_deref().unwrap_or("jsx/dom"))
            })
            .expect("a transform task");
        let applicable: Vec<_> = inputs
            .iter()
            .filter(|input| task.applies_to(input))
            .collect();
        // `--plain` counts the modules compiled without templates or components too.
        let plain = args.iter().any(|arg| arg == "--plain");
        let (handled, fallback): (Vec<_>, Vec<_>) = applicable.into_iter().partition(|input| {
            match solid_diff::rebuild_coverage(task, input) {
                Some(solid_diff::Coverage::Templates | solid_diff::Coverage::Components) => true,
                Some(solid_diff::Coverage::NoTemplates) => plain,
                Some(solid_diff::Coverage::Fallback(_)) | None => false,
            }
        });
        let time = |compiler: &dyn Compiler, inputs: &[&solid_diff::Input]| {
            let mut best = f64::INFINITY;
            for _ in 0..15 {
                let started = std::time::Instant::now();
                for input in inputs {
                    std::hint::black_box(compiler.run(task, input));
                }
                best = best.min(started.elapsed().as_secs_f64());
            }
            best
        };
        println!("{}: best of 15 single-threaded runs", task.name);
        for (label, set) in [
            (
                "compiled by the rebuild, with templates or components",
                &handled,
            ),
            ("falling back to legacy", &fallback),
        ] {
            let bytes: usize = set.iter().map(|input| input.source.len()).sum();
            let legacy = time(&Legacy, set);
            let rebuilt = time(&Rebuilt, set);
            println!("  {} inputs {label} ({} KiB)", set.len(), bytes / 1024);
            println!("    legacy  {:>9.2} ms", legacy * 1e3);
            println!(
                "    rebuilt {:>9.2} ms  ({:+.1}%)",
                rebuilt * 1e3,
                (rebuilt / legacy - 1.0) * 100.0
            );
        }
        return ExitCode::SUCCESS;
    }

    if args.iter().any(|arg| arg == "--coverage") {
        println!(
            "rebuilt `transform`: inputs compiled by the rebuild (the rest fall back to legacy)"
        );
        println!(
            "{:<36} {:>7} {:>9} {:>10} {:>11} {:>7}",
            "task", "inputs", "templates", "components", "neither", "share"
        );
        for (task, total, templates, components, plain) in coverage(&inputs, &tasks, threads) {
            println!(
                "{task:<36} {total:>7} {templates:>9} {components:>10} {plain:>11} {:>6.1}%",
                100.0 * (templates + components + plain) as f64 / total.max(1) as f64
            );
        }
        // Why `jsx/dom` and `jsx/ssr` fall back: the first unported construct of each module;
        // and SSR's without `hoistProps`, which it refuses props getters under.
        for name in [
            "jsx/dom",
            "jsx/ssr",
            "jsx/ssr/hoist-props-off",
            "jsx/universal",
            "jsx/dynamic",
        ] {
            let Some(task) = tasks.iter().find(|task| task.name == name) else {
                continue;
            };
            let mut reasons: BTreeMap<&str, Vec<&std::path::Path>> = BTreeMap::new();
            for input in inputs.iter().filter(|input| task.applies_to(input)) {
                if let Some(solid_diff::Coverage::Fallback(reason)) =
                    solid_diff::rebuild_coverage(task, input)
                {
                    reasons.entry(reason).or_default().push(&input.path);
                }
            }
            let mut reasons: Vec<_> = reasons.into_iter().collect();
            reasons.sort_by_key(|(_, paths)| std::cmp::Reverse(paths.len()));
            println!("\n{name} fallbacks by first unported construct:");
            for (reason, paths) in reasons {
                println!("  {:>6}  {reason}", paths.len());
                for path in paths.iter().take(if args.iter().any(|a| a == "--why") {
                    show
                } else {
                    0
                }) {
                    println!("          {}", path.display());
                }
            }
        }
        return ExitCode::SUCCESS;
    }

    let legacy = args.iter().any(|arg| arg == "--legacy");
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

    // The compiler a snapshot records or is compared with: the rebuild, or legacy under
    // `--legacy` while it is in the tree.
    let subject: &dyn Compiler = match (legacy, canonical) {
        (false, false) => &Rebuilt,
        (true, false) => &Legacy,
        (false, true) => &Canonicalized(&Rebuilt),
        (true, true) => &Canonicalized(&Legacy),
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

    let started = std::time::Instant::now();
    let passed = if legacy {
        // The in-process comparison with legacy, the oracle before the snapshot.
        differential(&inputs, &tasks, canonical, threads, show)
    } else {
        // The rebuild against the default snapshots. Without a corpus snapshot (a fresh
        // checkout, CI), the corpus is compared with legacy in-process while legacy remains.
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
                "no corpus snapshot at {} (--record writes it): the corpus against legacy, in-process",
                corpus_file.display()
            );
            passed &= differential(&corpus, &tasks, canonical, threads, show);
        }
        passed
    };
    println!("({:.1}s)", started.elapsed().as_secs_f64());
    for (task, total, templates, components, plain) in coverage(&inputs, &tasks, threads)
        .into_iter()
        .filter(|(task, ..)| task == "jsx/dom" || task == "jsx/ssr" || task == "jsx/universal")
    {
        println!(
            "rebuilt transform ({task}): {} of {total} inputs, {templates} with templates, {components} with components only (--coverage for every task)",
            templates + components + plain
        );
    }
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

/// Legacy and the rebuild in-process, field by field, in canonical form when `canonical`.
/// Whether they agree.
fn differential(
    inputs: &[solid_diff::Input],
    tasks: &[solid_diff::Task],
    canonical: bool,
    threads: usize,
    show: usize,
) -> bool {
    let report = if canonical {
        compare(
            &Canonicalized(&Legacy),
            &Canonicalized(&Rebuilt),
            inputs,
            tasks,
            threads,
        )
    } else {
        compare(&Legacy, &Rebuilt, inputs, tasks, threads)
    };
    println!(
        "legacy vs rebuilt{}: {} inputs × {} tasks: {} comparisons ({} agreed errors), {} differences",
        if canonical { " (canonical)" } else { "" },
        report.inputs,
        tasks.len(),
        report.comparisons,
        report.errors_agreed,
        report.differences.len(),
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
    report.differences.is_empty()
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
