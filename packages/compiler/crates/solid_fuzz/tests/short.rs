//! The gate: a fixed seed and a fixed number of iterations, generated and mutated, on the gate
//! tasks. Every outcome must have the properties of `solid_fuzz::properties`; and, while legacy
//! is in the tree, every input must come out of the rebuild byte-identical to legacy, or refused.
#![cfg(feature = "harness")]

use solid_fuzz::{Check, Config, Mode, gate_tasks, run, seeds};

const SEED: u64 = 0x5eed;
const ITERATIONS: u64 = 2_000;

/// Iterations of this run that violate a property today, each written up in `findings/`. A new
/// violation fails the gate; so does a listed one that no longer violates (remove it from the
/// list).
const KNOWN: &[(u64, &str)] = &[];

/// The same for the comparison with legacy, which also differs on the intended output changes of
/// `docs/simplification.md`. Goes with legacy.
const KNOWN_LEGACY: &[(u64, &str)] = &[
    // Step 8: a hole claims no node inside its run as its marker.
    (340, "5eed-340-claimed-marker.tsx"),
    // Step 9: a nested one-part SSR template keeps its ref temp.
    (840, "5eed-840-nested-ref.tsx"),
    (1152, "5eed-1152-nested-ref.tsx"),
    (1218, "5eed-1218-nested-ref.tsx"),
    (1338, "5eed-1338-nested-ref.tsx"),
    (1392, "5eed-1392-nested-ref.tsx"),
    // Step 16: an SSR statement root's temps are declared before its statement.
    (397, "5eed-397-ssr-temps.tsx"),
    (706, "5eed-706-ssr-temps.tsx"),
    (1315, "5eed-1315-ssr-temps.tsx"),
    (1319, "5eed-1319-ssr-temps.tsx"),
    (1751, "5eed-1751-ssr-temps.tsx"),
    (1857, "5eed-1857-ssr-temps.tsx"),
    // Batch 3, step 2: the printer keeps the parentheses of a comparison operand.
    (187, "5eed-187-parenthesized.tsx"),
    // Batch 3, step 3: a value folded through a binding is template text.
    (607, "5eed-607-folded-text.tsx"),
    (1184, "5eed-1184-folded-text.tsx"),
    (1320, "5eed-1320-folded-text.tsx"),
    (1372, "5eed-1372-folded-text.tsx"),
    (1626, "5eed-1626-folded-text.tsx"),
    (1704, "5eed-1704-folded-text.tsx"),
    // Batch 4: a boolean textarea default value is empty content.
    (1819, "5eed-1819-textarea.tsx"),
    // Batch 5: roots are laid out in source order, so the first error is the first in source
    // order.
    (852, "5eed-852-first-error.tsx"),
    (1419, "5eed-1419-first-error.tsx"),
];

#[test]
fn a_short_run_violates_no_property() {
    short_run(Check::Properties, KNOWN);
}

/// Goes with legacy.
#[test]
fn a_short_run_matches_legacy() {
    short_run(Check::Legacy, KNOWN_LEGACY);
}

fn short_run(check: Check, known: &[(u64, &str)]) {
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
            "#{index} no longer differs: remove it from the known list, and move findings/{file} into \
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
