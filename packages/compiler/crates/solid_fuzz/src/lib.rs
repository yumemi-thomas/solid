//! Fuzzing the rebuild.
//!
//! Each iteration generates a JSX module ([`generate::module`]) or mutates a known input
//! ([`generate::mutate`]), then checks it under every task. By default the checks are
//! properties no second compiler is needed for ([`properties`]): no panic, the same outcome
//! twice and on another thread, output that parses, prints back the same and declares every
//! element and template name it reads, and span independence. With [`Check::Legacy`] (while
//! legacy is in the tree) it runs `solid_diff`'s comparison instead: the rebuild must return
//! legacy's outcome byte for byte, either because it compiled the module identically or because
//! it refused it and legacy compiled it. A seed and an iteration index name an input exactly,
//! so a finding replays with `--seed <n> --start <index> --iterations 1`.

pub mod generate;

#[cfg(feature = "harness")]
mod check;
#[cfg(feature = "harness")]
pub mod properties;

#[cfg(feature = "harness")]
pub use check::*;
