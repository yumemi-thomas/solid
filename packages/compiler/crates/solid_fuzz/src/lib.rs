//! Fuzzing the rebuild.
//!
//! Each iteration generates a JSX module ([`generate::module`]) or mutates a known input
//! ([`generate::mutate`]), then checks it under every task for properties no second compiler
//! is needed for ([`properties`]): no panic, the same outcome twice and on another thread,
//! output that parses, prints back the same and declares every element and template name it
//! reads, and span independence. A seed and an iteration index name an input exactly,
//! so a finding replays with `--seed <n> --start <index> --iterations 1`.

pub mod generate;

#[cfg(feature = "harness")]
mod check;
#[cfg(feature = "harness")]
pub mod properties;

#[cfg(feature = "harness")]
pub use check::*;
