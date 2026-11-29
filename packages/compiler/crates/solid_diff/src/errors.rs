//! Error parity: which compile errors the rebuild raises itself, and which it leaves to legacy.
//!
//! The comparison already holds the two sides' error messages (positions included) equal on
//! every task. This counts, per kind of message, the errors the rebuild produced on its own
//! pipeline, so a gate can tell an error path the rebuild implements from one it never reaches.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::tasks::TaskKind;
use crate::{Compiler, Coverage, Input, Legacy, Rebuilt, Task, rebuild_coverage};

/// Who produced an error the rebuild returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// The rebuilt pipeline raised it.
    Rebuilt,
    /// The rebuilt `transform` refused the module, and legacy raised it.
    Fallback,
}

#[derive(Debug, Default, Clone)]
pub struct Class {
    /// Errors the rebuild raised, equal to legacy's.
    pub rebuilt: usize,
    /// Errors legacy raised for a module the rebuild refused.
    pub fallback: usize,
    /// The errors the two sides raised differently (a message or one side only).
    pub differed: usize,
    /// Task families the class was seen under (`jsx`, `lazy`, `refresh`, …).
    pub families: Vec<String>,
    /// One message, for the report.
    pub example: String,
}

/// Errors by kind of message.
#[derive(Debug, Default)]
pub struct ErrorParity {
    pub classes: BTreeMap<String, Class>,
}

impl ErrorParity {
    pub fn rebuilt(&self) -> usize {
        self.classes.values().map(|class| class.rebuilt).sum()
    }

    pub fn fallback(&self) -> usize {
        self.classes.values().map(|class| class.fallback).sum()
    }

    pub fn differed(&self) -> usize {
        self.classes.values().map(|class| class.differed).sum()
    }
}

/// A message's kind: its first sentence with the file prefix (`name.ts:4:12: `), quoted code,
/// tags and numbers taken out, so that "`classList` on <div> was removed … (3:4)" and
/// "`classList` on <li> was removed … (9:1)" are one kind.
pub fn class_of(message: &str) -> String {
    let mut message = message.lines().next().unwrap_or_default();
    // `server-fn.ts:4:12: …`: the pass's own location prefix.
    if let Some((head, rest)) = message.split_once(": ")
        && !head.contains(' ')
        && head.contains(':')
    {
        message = rest;
    }
    // The Vite chain names the step that failed.
    for step in ["lazy: ", "refresh: "] {
        message = message.strip_prefix(step).unwrap_or(message);
    }
    let mut kind = String::new();
    let mut close = None;
    for c in message.chars() {
        if let Some(end) = close {
            if c == end {
                close = None;
            }
            continue;
        }
        match c {
            '`' | '"' => {
                close = Some(c);
                kind.push('_');
            }
            '<' => {
                close = Some('>');
                kind.push_str("<_>");
            }
            '(' if kind.ends_with(' ') => break,
            '.' | '?' | ';' => break,
            c if c.is_ascii_digit() => {}
            c => kind.push(c),
        }
    }
    let kind = kind.trim();
    if kind.is_empty() {
        message.chars().take(40).collect()
    } else {
        kind.chars().take(90).collect()
    }
}

fn family(task: &Task) -> &str {
    task.name.split('/').next().unwrap_or(&task.name)
}

/// Whether the rebuilt side of `task` ran the rebuild for `input`, or left it to legacy.
fn source(task: &Task, input: &Input, error: &str) -> Source {
    match &task.kind {
        TaskKind::Transform(_) => match rebuild_coverage(task, input) {
            Some(Coverage::Fallback(_)) => Source::Fallback,
            _ => Source::Rebuilt,
        },
        // The chain's lazy and refresh steps are rebuilt; its transform is the rebuild's only
        // when it compiles the module (`vite_chain` has the same options).
        TaskKind::ViteChain { .. } => {
            if error.starts_with("lazy: ") || error.starts_with("refresh: ") {
                Source::Rebuilt
            } else {
                Source::Fallback
            }
        }
        // The typecheck projection is legacy's on both sides.
        TaskKind::TsrxProjection => Source::Fallback,
        TaskKind::Lazy { .. }
        | TaskKind::Refresh(_)
        | TaskKind::Directives(_)
        | TaskKind::SourceNames(_) => Source::Rebuilt,
    }
}

/// Every (input, task) pair where either side failed, by kind of message.
pub fn error_parity(inputs: &[Input], tasks: &[Task], threads: usize) -> ErrorParity {
    let next = AtomicUsize::new(0);
    let parts: Vec<BTreeMap<String, Class>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut classes: BTreeMap<String, Class> = BTreeMap::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(input) = inputs.get(index) else {
                            break;
                        };
                        for task in tasks.iter().filter(|task| task.applies_to(input)) {
                            let want = Legacy.run(task, input);
                            let got = Rebuilt.run(task, input);
                            let Some(message) = want.error.as_ref().or(got.error.as_ref()) else {
                                continue;
                            };
                            let class = classes.entry(class_of(message)).or_default();
                            if class.example.is_empty() {
                                class.example = message.lines().next().unwrap_or("").to_owned();
                            }
                            let family = family(task);
                            if !class.families.iter().any(|f| f == family) {
                                class.families.push(family.to_owned());
                            }
                            if want.error != got.error {
                                class.differed += 1;
                            } else {
                                match source(task, input, message) {
                                    Source::Rebuilt => class.rebuilt += 1,
                                    Source::Fallback => class.fallback += 1,
                                }
                            }
                        }
                    }
                    classes
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("worker panicked"))
            .collect()
    });
    let mut report = ErrorParity::default();
    for part in parts {
        for (key, class) in part {
            let total = report.classes.entry(key).or_default();
            total.rebuilt += class.rebuilt;
            total.fallback += class.fallback;
            total.differed += class.differed;
            if total.example.is_empty() {
                total.example = class.example;
            }
            for family in class.families {
                if !total.families.contains(&family) {
                    total.families.push(family);
                }
            }
        }
    }
    for class in report.classes.values_mut() {
        class.families.sort();
    }
    report
}
