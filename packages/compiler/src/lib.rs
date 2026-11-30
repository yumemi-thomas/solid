//! The compiler's host crate: the host-independent Rust API (`api.rs`, see the README) and the
//! napi binding. Each napi export (`exports.rs`) runs the compiler's pipeline (`rebuilt.rs`) on
//! the napi option and result types (`options.rs`); `typecheck.rs` is the TSRX typecheck
//! projection's export.

mod api;

// The host-independent Rust API (see the README).
#[cfg(all(feature = "tsrx", not(feature = "node")))]
pub use api::project_tsrx_for_typecheck;
pub use api::{
    CompileError, CompileErrorKind, CompileOptions, CompileOutput, Generate, Renderer, SourceNames,
    Syntax, Wrapper, compile, compile_program,
};
/// The scoped-CSS engine, which lives in its own crate.
pub use solid_style as style;
#[cfg(feature = "tsrx")]
pub use solid_tsrx_typecheck::{
    TsrxEmbeddedRegion, TsrxEmbeddedRegionKind, TsrxTypecheckMapping, TsrxTypecheckProjection,
    TsrxTypecheckProjectionOptions,
};

#[cfg(feature = "node")]
mod exports;
#[cfg(feature = "node")]
mod options;
#[cfg(feature = "node")]
pub mod rebuilt;
#[cfg(all(feature = "node", feature = "tsrx"))]
mod typecheck;

#[cfg(feature = "node")]
pub use exports::{
    transform, transform_directives, transform_lazy, transform_refresh, transform_source_names,
};
#[cfg(feature = "node")]
pub use options::{
    DirectiveImportOption, RefreshPassOption, RendererOption, ServerFunctionMeta,
    SourceNamesOption, TransformDirectivesOptions, TransformDirectivesResult, TransformLazyOptions,
    TransformOptions, TransformPassesOption, TransformRefreshOptions, TransformResult,
    TransformSourceNamesOptions,
};
#[cfg(all(feature = "node", feature = "tsrx"))]
pub use typecheck::{
    ProjectTsrxForTypecheckOptions, TsrxTypecheckEmbeddedRegion, TsrxTypecheckProjectionResult,
    project_tsrx_for_typecheck,
};
