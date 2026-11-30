//! The gate: a fixed seed and a fixed number of iterations, generated and mutated, on the gate
//! tasks. Every outcome must have the properties of `solid_fuzz::properties`; and, while legacy
//! is in the tree, every input must come out of the rebuild byte-identical to legacy, or refused.
#![cfg(feature = "harness")]

use solid_fuzz::{Check, Config, Mode, gate_tasks, run, seeds};

const SEED: u64 = 0x5eed;
const ITERATIONS: u64 = 2_000;

/// Iterations of this run that differ today, each written up in `findings/`. A new difference
/// fails the gate; so does a listed one that no longer differs (remove it from the list).
const KNOWN: &[(u64, &str)] = &[];

#[test]
fn a_short_run_violates_no_property() {
    short_run(Check::Properties);
}

/// Goes with legacy.
#[test]
fn a_short_run_matches_legacy() {
    short_run(Check::Legacy);
}

fn short_run(check: Check) {
    let tasks = gate_tasks();
    let seeds = seeds();
    assert!(seeds.len() > 1_000, "only {} seeds", seeds.len());
    let config = Config {
        seed: SEED,
        check,
        start: 0,
        iterations: ITERATIONS,
        threads: std::thread::available_parallelism().map_or(4, usize::from),
        mode: Mode::Both,
        tasks: &tasks,
        seeds: &seeds,
    };
    let (stats, findings) = run(&config);
    eprintln!("{stats:?}");
    let new: Vec<String> = findings
        .iter()
        .filter(|finding| !KNOWN.iter().any(|(index, _)| *index == finding.index))
        .map(|finding| match &finding.outcome {
            Err(panic) => format!("#{} panicked: {panic}", finding.index),
            Ok(differences) => format!(
                "#{} {} [{}]\n{}",
                finding.index, differences[0].task, differences[0].field, finding.input.source
            ),
        })
        .collect();
    assert!(new.is_empty(), "{}", new.join("\n\n"));
    for (index, file) in KNOWN {
        assert!(
            findings.iter().any(|finding| finding.index == *index),
            "#{index} no longer differs: remove it from KNOWN, and move findings/{file} into \
             solid_diff's probes"
        );
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("findings")
            .join(file);
        assert!(path.exists(), "{}", path.display());
    }
    // The run reaches the rebuild: modules it compiles itself, not only refusals and errors.
    assert_eq!(stats.iterations, ITERATIONS);
    assert!(stats.rebuilt_dom >= 500, "{stats:?}");
    assert!(stats.rebuilt_ssr >= 500, "{stats:?}");
    // The properties reach the rebuild's outputs and compare spans.
    if check == Check::Properties {
        assert!(stats.outputs_checked >= 10_000, "{stats:?}");
        assert!(stats.spans_compared >= 1_000, "{stats:?}");
    }
}
