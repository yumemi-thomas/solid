//! The gate: a fixed seed and a fixed number of iterations, generated and mutated, on the gate
//! tasks. Every input must come out of the rebuild byte-identical to legacy, or refused.
#![cfg(feature = "harness")]

use solid_fuzz::{Config, Mode, gate_tasks, run, seeds};

const SEED: u64 = 0x5eed;
const ITERATIONS: u64 = 2_000;

/// Iterations of this run that differ today, each written up in `findings/`. A new difference
/// fails the gate; so does a listed one that no longer differs (remove it from the list).
///
/// Until the gate checks properties instead of legacy (`docs/legacy-removal.md` §4.4), the
/// intended output changes of `docs/simplification.md` are listed here too.
const KNOWN: &[(u64, &str)] = &[
    // Step 8: a hole claims no node inside its run as its marker.
    (279, "5eed-279-claimed-marker.tsx"),
    (340, "5eed-340-claimed-marker.tsx"),
    (1366, "5eed-1366-claimed-marker.tsx"),
    // Step 9: a nested one-part SSR template keeps its ref temp.
    (700, "5eed-700-nested-ref.tsx"),
    (1152, "5eed-1152-nested-ref.tsx"),
    (1218, "5eed-1218-nested-ref.tsx"),
    (1338, "5eed-1338-nested-ref.tsx"),
    (1392, "5eed-1392-nested-ref.tsx"),
    // Step 16: an SSR statement root's temps are declared before its statement.
    (659, "5eed-659-ssr-temps.tsx"),
    (706, "5eed-706-ssr-temps.tsx"),
];

#[test]
fn a_short_run_finds_nothing_new() {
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
}
