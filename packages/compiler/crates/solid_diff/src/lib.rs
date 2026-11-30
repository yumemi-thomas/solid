//! Differential harness for the rebuild.
//!
//! Runs two [`Compiler`]s over every input and every task, and compares what
//! each returns (code, source map, CSS, metadata, or the error message) byte
//! for byte. The legacy compiler is the oracle; a rebuilt export may replace
//! it only when this reports no difference.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use napi::Either;
use solidjs_compiler::{RendererOption, SourceNamesOption};

pub mod canonical;
pub mod errors;
pub mod facts;
pub mod inputs;
pub mod passes;
pub mod snapshot;
pub mod tasks;

pub use canonical::{Canonicalized, canonical, canonical_equal};
pub use inputs::{Input, InputKind};
pub use tasks::{Coverage, Exports, LEGACY, REBUILT, Task, all_tasks, rebuild_coverage};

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

/// One implementation of the public compiler functions.
pub trait Compiler: Sync {
    fn name(&self) -> &'static str;
    fn run(&self, task: &Task, input: &Input) -> Outcome;
}

/// The compiler as it is today.
pub struct Legacy;

impl Compiler for Legacy {
    fn name(&self) -> &'static str {
        "legacy"
    }

    fn run(&self, task: &Task, input: &Input) -> Outcome {
        tasks::run(&LEGACY, task, input)
    }
}

/// The rebuild as the host routes it: ported exports on the rebuilt pipeline.
pub struct Rebuilt;

impl Compiler for Rebuilt {
    fn name(&self) -> &'static str {
        "rebuilt"
    }

    fn run(&self, task: &Task, input: &Input) -> Outcome {
        tasks::run(&REBUILT, task, input)
    }
}

#[derive(Debug)]
pub struct Difference {
    pub task: String,
    pub input: PathBuf,
    pub field: &'static str,
    pub expected: String,
    pub actual: String,
}

#[derive(Debug, Default)]
pub struct Report {
    pub inputs: usize,
    pub comparisons: usize,
    pub errors_agreed: usize,
    pub differences: Vec<Difference>,
}

/// Compares `actual` with `expected` on every (input, task) pair where the task applies.
pub fn compare(
    expected: &dyn Compiler,
    actual: &dyn Compiler,
    inputs: &[Input],
    tasks: &[Task],
    threads: usize,
) -> Report {
    let next = AtomicUsize::new(0);
    let results: Vec<Report> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut report = Report::default();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(input) = inputs.get(index) else {
                            break;
                        };
                        for task in tasks.iter().filter(|task| task.applies_to(input)) {
                            let want = expected.run(task, input);
                            let got = actual.run(task, input);
                            report.comparisons += 1;
                            if want.error.is_some() && want == got {
                                report.errors_agreed += 1;
                            }
                            report
                                .differences
                                .extend(differences(task, input, &want, &got));
                        }
                    }
                    report
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("worker panicked"))
            .collect()
    });
    let mut total = Report {
        inputs: inputs.len(),
        ..Report::default()
    };
    for report in results {
        total.comparisons += report.comparisons;
        total.errors_agreed += report.errors_agreed;
        total.differences.extend(report.differences);
    }
    total
        .differences
        .sort_by(|a, b| (&a.input, &a.task, a.field).cmp(&(&b.input, &b.task, b.field)));
    total
}

fn differences(task: &Task, input: &Input, want: &Outcome, got: &Outcome) -> Vec<Difference> {
    let fields: [(&'static str, Option<&str>, Option<&str>); 6] = [
        ("code", Some(&want.code), Some(&got.code)),
        ("map", want.map.as_deref(), got.map.as_deref()),
        ("css", want.css.as_deref(), got.css.as_deref()),
        (
            "css_hash",
            want.css_hash.as_deref(),
            got.css_hash.as_deref(),
        ),
        ("meta", want.meta.as_deref(), got.meta.as_deref()),
        ("error", want.error.as_deref(), got.error.as_deref()),
    ];
    fields
        .into_iter()
        .filter(|(_, a, b)| a != b)
        .map(|(field, a, b)| Difference {
            task: task.name.clone(),
            input: input.path.clone(),
            field,
            expected: a.unwrap_or("<none>").to_owned(),
            actual: b.unwrap_or("<none>").to_owned(),
        })
        .collect()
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
                                Coverage::Fallback(_) => {}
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
