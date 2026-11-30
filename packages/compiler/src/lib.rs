//! The napi host. Each export runs either the legacy compiler or the rebuilt pipeline
//! (`exports.rs`); `options.rs` holds the napi option and result types, which `rebuilt.rs`
//! adapts to the pipeline and `legacy.rs` to the legacy compiler; `stats.rs` counts, when asked,
//! how many `transform` calls the rebuild took; `typecheck.rs` is the TSRX typecheck
//! projection's export.

// The host-independent Rust API (see the README).
#[cfg(all(feature = "tsrx", not(feature = "node")))]
pub use solid_legacy::project_tsrx_for_typecheck;
pub use solid_legacy::{
    CompileError, CompileErrorKind, CompileOptions, CompileOutput, Generate, Renderer, SourceNames,
    Syntax, Wrapper, compile, compile_program, style,
};
#[cfg(feature = "tsrx")]
pub use solid_tsrx_typecheck::{
    TsrxEmbeddedRegion, TsrxEmbeddedRegionKind, TsrxTypecheckMapping, TsrxTypecheckProjection,
    TsrxTypecheckProjectionOptions,
};

#[cfg(feature = "node")]
mod exports;
#[cfg(feature = "node")]
pub mod legacy;
#[cfg(feature = "node")]
mod options;
#[cfg(feature = "node")]
pub mod rebuilt;
#[cfg(feature = "node")]
mod stats;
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
