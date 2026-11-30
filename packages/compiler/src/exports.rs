//! The napi exports, each on the compiler's pipeline (`rebuilt.rs`).

use napi::Result;
use napi_derive::napi;

use crate::options::{
    TransformDirectivesOptions, TransformDirectivesResult, TransformLazyOptions, TransformOptions,
    TransformRefreshOptions, TransformResult, TransformSourceNamesOptions,
};
use crate::rebuilt;

/// The `"use server"` directive pass — a second, independent transform over
/// the same parse infrastructure as the JSX pass. Applies to plain
/// `.js`/`.ts` modules as well as JSX/TSX.
#[napi]
pub fn transform_directives(
    code: String,
    options: Option<TransformDirectivesOptions>,
) -> Result<TransformDirectivesResult> {
    rebuilt::transform_directives(&code, options.as_ref())
}

/// The `lazy()` / `lazyModule()` module-URL pass — injects
/// `__SOLID_LAZY_MODULE__:` placeholder arguments into
/// `lazy(() => import("..."))` and `lazyModule(() => import("..."))` calls
/// for the bundler plugin to resolve. Ported from vite-plugin-solid's
/// `lazy-module-url` Babel plugin.
#[napi]
pub fn transform_lazy(
    code: String,
    options: Option<TransformLazyOptions>,
) -> Result<TransformResult> {
    rebuilt::transform_lazy(&code, options.as_ref())
}

/// The solid-refresh HMR pass — wraps components in `$$component(...)`
/// registrations targeting the frozen solid-refresh runtime ABI. Ported from
/// the `solid-refresh` Babel plugin (jsx: false mode).
#[napi]
pub fn transform_refresh(
    code: String,
    options: Option<TransformRefreshOptions>,
) -> Result<TransformResult> {
    rebuilt::transform_refresh(&code, options.as_ref())
}

/// The `sourceNames.primitives` pass — names `createSignal`/`createMemo`/
/// `createStore`/… calls after the identifier they are declared as
/// (`createSignal(0, { name: "count" })`), prefixed with the enclosing
/// non-component function (`createCounter.count`). Plain JavaScript, so it
/// applies to `.js`/`.ts` modules as well as JSX/TSX.
#[napi]
pub fn transform_source_names(
    code: String,
    options: Option<TransformSourceNamesOptions>,
) -> Result<TransformResult> {
    rebuilt::transform_source_names(&code, options.as_ref())
}

/// The JSX transform. With `passes`, they run before it on the same parse and print.
#[napi]
pub fn transform(code: String, options: Option<TransformOptions>) -> Result<TransformResult> {
    rebuilt::transform(&code, options)
}
