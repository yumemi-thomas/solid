//! Snapshots: every outcome of one build, hashed, so a later build (another oxc or Rust
//! version, say) can be compared with it. The hash is FNV-1a, stable across toolchains.
//!
//! Keys are paths relative to the repository root ([`Input::key`]), so a snapshot recorded in
//! one checkout holds in another. The in-repo inputs' snapshot is committed ([`repo_file`]);
//! the fetched corpus's lives beside it under the ignored cache ([`corpus_file`]).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{Compiler, Input, Outcome, Task, compiler_dir};

/// The committed snapshot of the in-repo inputs: fixtures, probes, pass fixtures,
/// `packages/web/test` and `examples`.
pub fn repo_file() -> PathBuf {
    compiler_dir().join("crates/solid_diff/snapshot.tsv")
}

/// The snapshot of the fetched corpus, next to the checkouts (ignored by git).
pub fn corpus_file() -> PathBuf {
    compiler_dir().join("corpus/.cache/snapshot.tsv")
}

pub fn fnv1a(parts: &[&str]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.as_bytes().iter().chain([0xff_u8].iter()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// One hash per field, so a moved snapshot names what moved.
pub fn hash_outcome(outcome: &Outcome) -> String {
    let field =
        |value: Option<&str>| value.map_or("-".to_owned(), |v| format!("{:016x}", fnv1a(&[v])));
    [
        field(Some(&outcome.code)),
        field(outcome.map.as_deref()),
        field(outcome.css.as_deref()),
        field(outcome.css_hash.as_deref()),
        field(outcome.meta.as_deref()),
        field(outcome.error.as_deref()),
    ]
    .join(" ")
}

/// The first line of a snapshot recorded with `--canonical`: its hashes are of canonical
/// outcomes ([`crate::canonical`]), which only a canonical run compares with.
pub const CANONICAL_HEADER: &str = "# canonical\n";

/// Whether `snapshot` was recorded with `--canonical`.
pub fn is_canonical(snapshot: &str) -> bool {
    snapshot.starts_with(CANONICAL_HEADER)
}

pub const FIELDS: [&str; 6] = ["code", "map", "css", "css_hash", "meta", "error"];

/// `task \t path \t hashes`, sorted.
pub fn record(compiler: &dyn Compiler, inputs: &[Input], tasks: &[Task], threads: usize) -> String {
    let lines = Mutex::new(BTreeMap::new());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(input) = inputs.get(index) else {
                        break;
                    };
                    let mut local = Vec::new();
                    for task in tasks.iter().filter(|task| task.applies_to(input)) {
                        let key = format!("{}\t{}", task.name, input.key());
                        local.push((key, hash_outcome(&compiler.run(task, input))));
                    }
                    lines.lock().unwrap().extend(local);
                }
            });
        }
    });
    let mut out = String::new();
    for (key, value) in lines.into_inner().unwrap() {
        let _ = writeln!(out, "{key}\t{value}");
    }
    out
}

pub struct Moved {
    pub task: String,
    pub path: String,
    pub fields: Vec<&'static str>,
}

/// The lines of `snapshot` whose (task, key) is among `recorded`'s: a snapshot cut to what a
/// filtered run recorded, so the inputs and tasks it left out do not show as moved.
pub fn restrict(snapshot: &str, recorded: &str) -> String {
    let keys: std::collections::HashSet<&str> = recorded.lines().filter_map(key_of).collect();
    snapshot
        .lines()
        .filter(|line| key_of(line).is_some_and(|key| keys.contains(key)))
        .flat_map(|line| [line, "\n"])
        .collect()
}

/// `task \t path`, the part of a line before the hashes.
fn key_of(line: &str) -> Option<&str> {
    let task = line.find('\t')?;
    let path = line[task + 1..].find('\t')?;
    Some(&line[..task + 1 + path])
}

/// Entries whose hashes differ, plus entries present on one side only (field `*`).
pub fn compare(before: &str, after: &str) -> Vec<Moved> {
    let parse = |text: &str| -> BTreeMap<(String, String), Vec<String>> {
        text.lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let task = parts.next()?.to_owned();
                let path = parts.next()?.to_owned();
                let hashes = parts.next()?.split(' ').map(str::to_owned).collect();
                Some(((task, path), hashes))
            })
            .collect()
    };
    let before = parse(before);
    let after = parse(after);
    let mut moved = Vec::new();
    for (key, old) in &before {
        match after.get(key) {
            None => moved.push(Moved {
                task: key.0.clone(),
                path: key.1.clone(),
                fields: vec!["*"],
            }),
            Some(new) => {
                let fields: Vec<_> = FIELDS
                    .iter()
                    .zip(old.iter().zip(new))
                    .filter(|(_, (a, b))| a != b)
                    .map(|(field, _)| *field)
                    .collect();
                if !fields.is_empty() {
                    moved.push(Moved {
                        task: key.0.clone(),
                        path: key.1.clone(),
                        fields,
                    });
                }
            }
        }
    }
    for key in after.keys().filter(|key| !before.contains_key(*key)) {
        moved.push(Moved {
            task: key.0.clone(),
            path: key.1.clone(),
            fields: vec!["*"],
        });
    }
    moved
}
