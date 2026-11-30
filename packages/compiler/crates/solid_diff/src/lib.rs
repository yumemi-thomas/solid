//! The compiler's snapshot harness.
//!
//! Runs the compiler over every input and every task, and records what it returns (code,
//! source map, CSS, metadata, or the error message) as a snapshot (`snapshot.rs`) that later
//! runs are compared with field by field: an output change is intended, one kind per commit, or
//! a regression.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use napi::Either;
use solidjs_compiler::{RendererOption, SourceNamesOption};

pub mod canonical;
pub mod inputs;
pub mod passes;
pub mod snapshot;
pub mod tasks;

pub use canonical::{Canonicalized, canonical, canonical_equal};
pub use inputs::{Input, InputKind};
pub use tasks::{Coverage, Task, all_tasks, rebuild_coverage};

/// Everything a compiler call returns, flattened so two results compare with `==`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Outcome {
    pub code: String,
    pub map: Option<String>,
    pub css: Option<String>,
    pub css_hash: Option<String>,
    /// Pass-specific results, serialized (server-function metadata, projection mappings).
    pub meta: Option<String>,
    pub error: Option<String>,
}

/// A compiler: the binding's exports ([`Rebuilt`]), or a view of them ([`Canonicalized`]).
pub trait Compiler: Sync {
    fn name(&self) -> &'static str;
    fn run(&self, task: &Task, input: &Input) -> Outcome;
}

/// The compiler, through the exports as the napi binding exposes them.
pub struct Rebuilt;

impl Compiler for Rebuilt {
    fn name(&self) -> &'static str {
        "rebuilt"
    }

    fn run(&self, task: &Task, input: &Input) -> Outcome {
        tasks::run(task, input)
    }
}

/// One field of one outcome that is wrong (a violated property, in `solid_fuzz`).
#[derive(Debug)]
pub struct Difference {
    pub task: String,
    pub input: PathBuf,
    pub field: &'static str,
    pub expected: String,
    pub actual: String,
}

/// Per `transform` task: (task, applicable inputs, compiled with templates, compiled with
/// component calls and no template, compiled without either).
pub fn coverage(
    inputs: &[Input],
    tasks: &[Task],
    threads: usize,
) -> Vec<(String, usize, usize, usize, usize)> {
    let next = AtomicUsize::new(0);
    let counts: Vec<Vec<[usize; 4]>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut counts = vec![[0usize; 4]; tasks.len()];
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(input) = inputs.get(index) else {
                            break;
                        };
                        for (count, task) in counts.iter_mut().zip(tasks) {
                            if !task.applies_to(input) {
                                continue;
                            }
                            let Some(coverage) = rebuild_coverage(task, input) else {
                                continue;
                            };
                            count[0] += 1;
                            match coverage {
                                Coverage::Templates => count[1] += 1,
                                Coverage::Components => count[2] += 1,
                                Coverage::NoTemplates => count[3] += 1,
                            }
                        }
                    }
                    counts
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("worker panicked"))
            .collect()
    });
    tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| matches!(task.kind, tasks::TaskKind::Transform(_)))
        .map(|(index, task)| {
            let total = counts.iter().fold([0; 4], |sum, c| {
                [
                    sum[0] + c[index][0],
                    sum[1] + c[index][1],
                    sum[2] + c[index][2],
                    sum[3] + c[index][3],
                ]
            });
            (task.name.clone(), total[0], total[1], total[2], total[3])
        })
        .collect()
}

/// The `packages/compiler` directory.
pub fn compiler_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("compiler dir")
}

/// The repository root, which snapshot keys are relative to.
pub fn repo_dir() -> &'static Path {
    static REPO: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    REPO.get_or_init(|| {
        compiler_dir()
            .parent()
            .and_then(Path::parent)
            .expect("the repository root")
            .to_path_buf()
    })
}

pub(crate) fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

// Option builders shared by the task table.

pub(crate) fn either_bool(value: bool) -> Option<Either<bool, String>> {
    Some(Either::A(value))
}

pub(crate) fn either_name(value: &str) -> Option<Either<bool, String>> {
    Some(Either::B(value.to_owned()))
}

pub(crate) fn source_names_all() -> Option<Either<bool, SourceNamesOption>> {
    Some(Either::B(SourceNamesOption {
        components: Some(true),
        bindings: Some(true),
        locations: Some(true),
    }))
}

pub(crate) fn dom_renderer(elements: &[&str]) -> Option<Vec<RendererOption>> {
    Some(vec![RendererOption {
        name: "dom".to_owned(),
        module_name: Some("@solidjs/web".to_owned()),
        elements: elements.iter().map(|tag| (*tag).to_owned()).collect(),
    }])
}
