//! The napi host. Each export runs either the legacy compiler or the rebuilt pipeline
//! (`exports.rs`); `rebuilt.rs` adapts napi options to the pipeline; `stats.rs` counts, when
//! asked, how many `transform` calls the rebuild took.

pub use solid_legacy::*;

#[cfg(feature = "node")]
mod exports;
#[cfg(feature = "node")]
pub mod rebuilt;
#[cfg(feature = "node")]
mod stats;

// Named, so they take precedence over the legacy functions of the same name.
#[cfg(all(feature = "node", feature = "tsrx"))]
pub use exports::project_tsrx_for_typecheck;
#[cfg(feature = "node")]
pub use exports::{
    transform, transform_directives, transform_lazy, transform_refresh, transform_source_names,
};
