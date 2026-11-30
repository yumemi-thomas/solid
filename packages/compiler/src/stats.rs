//! Opt-in coverage counter for `transform` on the rebuilt pipeline.
//!
//! With `SOLID_COMPILER_STATS` set, every `transform` call that tries the rebuild
//! (`SOLID_COMPILER_PIPELINE=new` or `both`) is counted per generate mode: compiled by the
//! rebuild, or refused and compiled by legacy, with the refusal reason. The totals are written
//! once, when the process exits: to stderr for `1`, `true` or `stderr`, otherwise appended as
//! one JSON line to the file the variable names (so a build that runs several processes leaves
//! one line per process). Unset, the only cost is one load of an initialized `OnceLock`. The
//! WASI binding ignores the variable.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::options::TransformOptions;

enum Sink {
    Stderr,
    File(PathBuf),
}

#[derive(Default)]
struct Counts {
    /// Per generate mode: (rebuilt, fallback).
    modes: BTreeMap<&'static str, (u64, u64)>,
    /// Per (generate mode, refusal reason).
    reasons: HashMap<(&'static str, &'static str), u64>,
}

static COUNTS: Mutex<Option<Counts>> = Mutex::new(None);

fn sink() -> Option<&'static Sink> {
    static SINK: OnceLock<Option<Sink>> = OnceLock::new();
    SINK.get_or_init(|| {
        if cfg!(target_family = "wasm") {
            return None;
        }
        let value = std::env::var_os("SOLID_COMPILER_STATS")?;
        let sink = match value.to_str() {
            Some("" | "0" | "false") => return None,
            Some("1" | "true" | "stderr") => Sink::Stderr,
            _ => Sink::File(PathBuf::from(value)),
        };
        register_report();
        Some(sink)
    })
    .as_ref()
}

/// The generate mode `options` select, as the stats name it.
fn mode(options: Option<&TransformOptions>) -> &'static str {
    let hydratable = options.and_then(|o| o.hydratable).unwrap_or(false);
    match (options.and_then(|o| o.generate.as_deref()), hydratable) {
        (None | Some("dom"), false) => "dom",
        (None | Some("dom"), true) => "dom-hydratable",
        (Some("ssr"), false) => "ssr",
        (Some("ssr"), true) => "ssr-hydratable",
        (Some("universal"), _) => "universal",
        (Some("dynamic"), _) => "dynamic",
        _ => "other",
    }
}

/// Counts one `transform` call: compiled by the rebuild (`refused` is `None`), or refused for
/// that reason.
pub fn record(options: Option<&TransformOptions>, refused: Option<&'static str>) {
    if sink().is_none() {
        return;
    }
    let mode = mode(options);
    let mut counts = COUNTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let counts = counts.get_or_insert_with(Counts::default);
    let entry = counts.modes.entry(mode).or_default();
    match refused {
        None => entry.0 += 1,
        Some(reason) => {
            entry.1 += 1;
            *counts.reasons.entry((mode, reason)).or_default() += 1;
        }
    }
}

/// The refusals, most frequent first.
fn top_reasons(counts: &Counts) -> Vec<(&'static str, &'static str, u64)> {
    let mut reasons: Vec<_> = counts
        .reasons
        .iter()
        .map(|(&(mode, reason), &count)| (mode, reason, count))
        .collect();
    reasons.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(b.0)).then(a.1.cmp(b.1)));
    reasons
}

fn text(counts: &Counts) -> String {
    let (rebuilt, fallback) = counts
        .modes
        .values()
        .fold((0, 0), |(r, f), &(a, b)| (r + a, f + b));
    let mut out = format!(
        "[@solidjs/compiler stats] transform: {rebuilt} rebuilt, {fallback} legacy fallback (pid {})\n",
        std::process::id()
    );
    for (mode, (rebuilt, fallback)) in &counts.modes {
        let _ = writeln!(
            out,
            "  {mode:<16} {rebuilt:>7} rebuilt {fallback:>7} fallback"
        );
    }
    let reasons = top_reasons(counts);
    if !reasons.is_empty() {
        out.push_str("  top refusals:\n");
        for (mode, reason, count) in reasons.iter().take(15) {
            let _ = writeln!(out, "  {count:>7}  {mode:<16} {reason}");
        }
    }
    out
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json(counts: &Counts) -> String {
    let modes = counts
        .modes
        .iter()
        .map(|(mode, (rebuilt, fallback))| {
            format!(
                "{}:{{\"rebuilt\":{rebuilt},\"fallback\":{fallback}}}",
                json_string(mode)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let reasons = top_reasons(counts)
        .iter()
        .map(|(mode, reason, count)| {
            format!(
                "{{\"mode\":{},\"reason\":{},\"count\":{count}}}",
                json_string(mode),
                json_string(reason)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"pid\":{},\"modes\":{{{modes}}},\"refusals\":[{reasons}]}}\n",
        std::process::id()
    )
}

extern "C" fn report() {
    // Nothing may unwind out of an exit handler.
    let _ = std::panic::catch_unwind(|| {
        let Some(sink) = sink() else { return };
        let counts = COUNTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(counts) = counts.as_ref() else {
            return;
        };
        match sink {
            Sink::Stderr => {
                let _ = std::io::stderr().write_all(text(counts).as_bytes());
            }
            Sink::File(path) => {
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = file.write_all(json(counts).as_bytes());
                }
            }
        }
    });
}

#[cfg(not(target_family = "wasm"))]
unsafe extern "C" {
    fn atexit(callback: extern "C" fn()) -> std::ffi::c_int;
}

/// Node exits through the C runtime's `exit`, which runs the handlers `atexit` registered.
#[cfg(not(target_family = "wasm"))]
fn register_report() {
    // SAFETY: `report` is a plain `extern "C" fn()` that lives as long as the process, and it
    // catches every panic.
    unsafe {
        atexit(report);
    }
}

/// Never called: [`sink`] ignores the variable on the WASI binding, whose instance does not
/// see the host process exit.
#[cfg(target_family = "wasm")]
fn register_report() {
    let _: extern "C" fn() = report;
}
