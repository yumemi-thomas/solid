//! The napi exports. An export the rebuild has ported runs the rebuilt pipeline; the others run
//! the legacy compiler. `SOLID_COMPILER_PIPELINE` overrides the choice for every ported export:
//! `legacy`, `new`, or `both` (run the two, and fail when their output differs).

use std::sync::OnceLock;

use napi::{Error, Result};
use napi_derive::napi;
use solid_legacy::{
    TransformDirectivesOptions, TransformDirectivesResult, TransformLazyOptions, TransformOptions,
    TransformRefreshOptions, TransformResult, TransformSourceNamesOptions,
};

use crate::rebuilt;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pipeline {
    Legacy,
    New,
    Both,
}

fn pipeline() -> Pipeline {
    static PIPELINE: OnceLock<Pipeline> = OnceLock::new();
    *PIPELINE.get_or_init(
        || match std::env::var("SOLID_COMPILER_PIPELINE").as_deref() {
            Ok("legacy") => Pipeline::Legacy,
            Ok("both") => Pipeline::Both,
            _ => Pipeline::New,
        },
    )
}

/// Runs a ported export on the selected pipeline.
fn route(
    export: &str,
    filename: Option<&str>,
    new: impl FnOnce() -> Result<TransformResult>,
    legacy: impl FnOnce() -> Result<TransformResult>,
) -> Result<TransformResult> {
    route_with(export, filename, new, legacy, |a, b| {
        a.code == b.code && a.map == b.map && a.css == b.css && a.css_hash == b.css_hash
    })
}

/// [`route`] for any result type, compared with `same`.
fn route_with<R>(
    export: &str,
    filename: Option<&str>,
    new: impl FnOnce() -> Result<R>,
    legacy: impl FnOnce() -> Result<R>,
    same: impl FnOnce(&R, &R) -> bool,
) -> Result<R> {
    match pipeline() {
        Pipeline::New => new(),
        Pipeline::Legacy => legacy(),
        Pipeline::Both => {
            let rebuilt = new();
            let expected = legacy();
            let same = match (&rebuilt, &expected) {
                (Ok(a), Ok(b)) => same(a, b),
                (Err(a), Err(b)) => a.reason == b.reason,
                _ => false,
            };
            if same {
                expected
            } else {
                Err(Error::from_reason(format!(
                    "{export}: the rebuilt pipeline's output differs from legacy for {}",
                    filename.unwrap_or("<no filename>")
                )))
            }
        }
    }
}

/// Experimental host-independent TSRX projection for typechecking tools.
#[cfg(feature = "tsrx")]
#[napi]
pub fn project_tsrx_for_typecheck(
    code: String,
    options: Option<solid_legacy::ProjectTsrxForTypecheckOptions>,
) -> Result<solid_legacy::TsrxTypecheckProjectionResult> {
    solid_legacy::project_tsrx_for_typecheck_node(code, options)
}

/// The `"use server"` directive pass — a second, independent transform over
/// the same parse infrastructure as the JSX pass. Applies to plain
/// `.js`/`.ts` modules as well as JSX/TSX.
#[napi]
pub fn transform_directives(
    code: String,
    options: Option<TransformDirectivesOptions>,
) -> Result<TransformDirectivesResult> {
    let filename = options.as_ref().and_then(|o| o.filename.clone());
    route_with(
        "transformDirectives",
        filename.as_deref(),
        || rebuilt::transform_directives(&code, options.as_ref()),
        || solid_legacy::transform_directives(code.clone(), options.as_ref().map(clone_directives)),
        |a, b| {
            let functions = |result: &TransformDirectivesResult| {
                result
                    .functions
                    .iter()
                    .map(|f| (f.id.clone(), f.name.clone(), f.exports.clone()))
                    .collect::<Vec<_>>()
            };
            a.code == b.code && a.map == b.map && a.valid == b.valid && functions(a) == functions(b)
        },
    )
}

fn clone_directives(options: &TransformDirectivesOptions) -> TransformDirectivesOptions {
    let clone_import =
        |option: &solid_legacy::DirectiveImportOption| solid_legacy::DirectiveImportOption {
            kind: option.kind.clone(),
            name: option.name.clone(),
            source: option.source.clone(),
        };
    TransformDirectivesOptions {
        filename: options.filename.clone(),
        root: options.root.clone(),
        mode: options.mode.clone(),
        env: options.env.clone(),
        directive: options.directive.clone(),
        source_map: options.source_map,
        register: options.register.as_ref().map(clone_import),
        create: options.create.as_ref().map(clone_import),
    }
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
    let filename = options.as_ref().and_then(|o| o.filename.clone());
    route(
        "transformLazy",
        filename.as_deref(),
        || rebuilt::transform_lazy(&code, options.as_ref()),
        || solid_legacy::transform_lazy(code.clone(), options.as_ref().map(clone_lazy)),
    )
}

fn clone_lazy(options: &TransformLazyOptions) -> TransformLazyOptions {
    TransformLazyOptions {
        filename: options.filename.clone(),
        source_map: options.source_map,
    }
}

/// The solid-refresh HMR pass — wraps components in `$$component(...)`
/// registrations targeting the frozen solid-refresh runtime ABI. Ported from
/// the `solid-refresh` Babel plugin (jsx: false mode).
#[napi]
pub fn transform_refresh(
    code: String,
    options: Option<TransformRefreshOptions>,
) -> Result<TransformResult> {
    let filename = options.as_ref().and_then(|o| o.filename.clone());
    route(
        "transformRefresh",
        filename.as_deref(),
        || rebuilt::transform_refresh(&code, options.as_ref()),
        || solid_legacy::transform_refresh(code.clone(), options.as_ref().map(clone_refresh)),
    )
}

fn clone_refresh(options: &TransformRefreshOptions) -> TransformRefreshOptions {
    TransformRefreshOptions {
        filename: options.filename.clone(),
        bundler: options.bundler.clone(),
        fix_render: options.fix_render,
        granular: options.granular,
        jsx: options.jsx,
        import_source: options.import_source.clone(),
        source_map: options.source_map,
    }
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
    let filename = options.as_ref().and_then(|o| o.filename.clone());
    route(
        "transformSourceNames",
        filename.as_deref(),
        || rebuilt::transform_source_names(&code, options.as_ref()),
        || {
            solid_legacy::transform_source_names(
                code.clone(),
                options.as_ref().map(clone_source_names),
            )
        },
    )
}

fn clone_source_names(options: &TransformSourceNamesOptions) -> TransformSourceNamesOptions {
    TransformSourceNamesOptions {
        filename: options.filename.clone(),
        locations: options.locations,
        root: options.root.clone(),
        source_map: options.source_map,
    }
}

#[napi]
pub fn transform(code: String, options: Option<TransformOptions>) -> Result<TransformResult> {
    solid_legacy::transform(code, options)
}
