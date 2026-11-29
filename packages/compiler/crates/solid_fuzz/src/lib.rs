//! Differential fuzzing of the rebuild against legacy.
//!
//! Each iteration generates a JSX module ([`generate::module`]) or mutates a known input
//! ([`generate::mutate`]), then runs `solid_diff`'s comparison on it: under every task the rebuild
//! must return legacy's outcome byte for byte (code, map, CSS, error message), either because it
//! compiled the module identically or because it refused it and legacy compiled it. A seed and
//! an iteration index name an input exactly, so a finding replays with `--seed <n> --start <index> --iterations 1`.

pub mod generate;

#[cfg(feature = "harness")]
mod check;

#[cfg(feature = "harness")]
pub use check::*;
