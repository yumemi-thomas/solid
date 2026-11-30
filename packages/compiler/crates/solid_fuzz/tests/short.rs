//! The gate: a fixed seed and a fixed number of iterations, generated and mutated, on the gate
//! tasks. Every outcome must have the properties of `solid_fuzz::properties`.
#![cfg(feature = "harness")]

use solid_fuzz::{Config, Mode, gate_tasks, run, seeds};

const SEED: u64 = 0x5eed;
const ITERATIONS: u64 = 2_000;

/// Iterations of this run that violate a property today, each written up in `findings/`. A new
/// violation fails the gate; so does a listed one that no longer violates (remove it from the
/// list).
const KNOWN: &[(u64, &str)] = &[];

#[test]
fn a_short_run_violates_no_property() {
    let known = KNOWN;
    let tasks = gate_tasks();
    let seeds = seeds();
    assert!(seeds.len() > 1_000, "only {} seeds", seeds.len());
    let config = Config {
        seed: SEED,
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
        .filter(|finding| !known.iter().any(|(index, _)| *index == finding.index))
        .map(|finding| match &finding.outcome {
            Err(panic) => format!("#{} panicked: {panic}", finding.index),
            Ok(differences) => format!(
                "#{} {} [{}]\n{}",
                finding.index, differences[0].task, differences[0].field, finding.input.source
            ),
        })
        .collect();
    assert!(new.is_empty(), "{}", new.join("\n\n"));
    for (index, file) in known {
        assert!(
            findings.iter().any(|finding| finding.index == *index),
            "#{index} no longer violates a property: remove it from the known list, and move findings/{file} into \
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
    assert!(stats.outputs_checked >= 10_000, "{stats:?}");
    assert!(stats.spans_compared >= 1_000, "{stats:?}");
}
