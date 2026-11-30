//! The napi exports. An export the rebuild has ported runs the rebuilt pipeline; the others run
//! the legacy compiler. `SOLID_COMPILER_PIPELINE` overrides the choice for every ported export:
//! `legacy`, `new`, or `both` (run the two, and fail when their output differs).
//!
//! `transform` defaults to the rebuild too: `generate: "dom"`, `"ssr"` (hydratable or not),
//! `"universal"` and `"dynamic"` (not dev output without hydration) take it for every module it
//! implements, and legacy compiles the modules (and options) it refuses. `legacy` sends every
//! module to legacy (the rollback switch); under `both` a module the rebuild compiles must match
//! legacy.

use std::sync::OnceLock;

use napi::{Error, Result};
use napi_derive::napi;

use crate::options::{
    TransformDirectivesOptions, TransformDirectivesResult, TransformLazyOptions, TransformOptions,
    TransformRefreshOptions, TransformResult, TransformSourceNamesOptions,
};
use crate::{legacy, rebuilt, stats};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pipeline {
    Legacy,
    New,
    Both,
}

/// The pipeline `SOLID_COMPILER_PIPELINE` names, if it names one.
fn chosen_pipeline() -> Option<Pipeline> {
    static PIPELINE: OnceLock<Option<Pipeline>> = OnceLock::new();
    *PIPELINE.get_or_init(
        || match std::env::var("SOLID_COMPILER_PIPELINE").as_deref() {
            Ok("legacy") => Some(Pipeline::Legacy),
            Ok("new") => Some(Pipeline::New),
            Ok("both") => Some(Pipeline::Both),
            _ => None,
        },
    )
}

/// The pipeline of a fully ported export: the rebuild unless the variable says otherwise.
fn pipeline() -> Pipeline {
    chosen_pipeline().unwrap_or(Pipeline::New)
}

/// Runs a ported export on the selected pipeline.
fn route(
    export: &str,
    filename: Option<&str>,
    new: impl FnOnce() -> Result<TransformResult>,
    legacy: impl FnOnce() -> Result<TransformResult>,
) -> Result<TransformResult> {
    route_with(export, filename, new, legacy, same_result)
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
            checked(export, filename, rebuilt, legacy(), same)
        }
    }
}

/// Under `both`: legacy's result when the rebuild's matches it (the same output, or an error
/// with the same message), otherwise an error naming the export and the file.
fn checked<R>(
    export: &str,
    filename: Option<&str>,
    rebuilt: Result<R>,
    expected: Result<R>,
    same: impl FnOnce(&R, &R) -> bool,
) -> Result<R> {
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

/// Whether two `TransformResult`s are the same: every field the napi result carries.
fn same_result(a: &TransformResult, b: &TransformResult) -> bool {
    let TransformResult {
        code,
        map,
        css,
        css_hash,
    } = a;
    *code == b.code && *map == b.map && *css == b.css && *css_hash == b.css_hash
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
        || legacy::transform_directives(code.clone(), options.clone()),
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
        || legacy::transform_lazy(code.clone(), options.clone()),
    )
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
        || legacy::transform_refresh(code.clone(), options.clone()),
    )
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
        || legacy::transform_source_names(code.clone(), options.clone()),
    )
}

// The JSX transform. The rebuild compiles every module it implements, and legacy the ones it
// refuses; `SOLID_COMPILER_PIPELINE=legacy` compiles every module on legacy.
//
// With `passes`, the rebuild runs them and the JSX pass on one parse. Legacy has no such
// pipeline: where it compiles the module, the passes run as their own exports first (`chained`).
#[napi]
pub fn transform(code: String, options: Option<TransformOptions>) -> Result<TransformResult> {
    let pipeline = pipeline();
    let passes = options.as_ref().is_some_and(|o| o.passes.is_some());
    if pipeline == Pipeline::Legacy {
        return if passes {
            chained(code, options.unwrap_or_default())
        } else {
            legacy::transform(code, options)
        };
    }
    let rebuilt = rebuilt::transform_or_reason(&code, options.as_ref());
    stats::record(options.as_ref(), rebuilt.as_ref().err().copied());
    let Ok(rebuilt) = rebuilt else {
        return if passes {
            chained(code, options.unwrap_or_default())
        } else {
            legacy::transform(code, options)
        };
    };
    if pipeline == Pipeline::New {
        return rebuilt;
    }
    let filename = options.as_ref().and_then(|o| o.filename.clone());
    if passes {
        // One map against three composed: the code must match, the maps need not.
        let expected = chained(code, options.unwrap_or_default());
        return checked(
            "transform",
            filename.as_deref(),
            rebuilt,
            expected,
            |a, b| a.code == b.code && a.css == b.css && a.css_hash == b.css_hash,
        );
    }
    let expected = legacy::transform(code, options);
    checked(
        "transform",
        filename.as_deref(),
        rebuilt,
        expected,
        same_result,
    )
}

/// `transform` with `passes` as the Vite plugin chained it before the option: `transformLazy`,
/// then `transformRefresh`, then `transform` without `passes`, with their maps composed.
fn chained(code: String, mut options: TransformOptions) -> Result<TransformResult> {
    let passes = options.passes.take().unwrap_or_default();
    let filename = options.filename.clone();
    let source_map = options.source_map;
    let mut code = code;
    let mut maps = Vec::new();
    if passes.lazy == Some(true) {
        let lazy = transform_lazy(
            code,
            Some(TransformLazyOptions {
                filename: filename.clone(),
                source_map,
            }),
        )?;
        code = lazy.code;
        maps.extend(lazy.map);
    }
    if let Some(refresh) = passes.refresh {
        let refreshed = transform_refresh(
            code,
            Some(TransformRefreshOptions {
                filename,
                bundler: refresh.bundler,
                fix_render: refresh.fix_render,
                granular: refresh.granular,
                jsx: Some(false),
                import_source: refresh.import_source,
                source_map,
            }),
        )?;
        code = refreshed.code;
        maps.extend(refreshed.map);
    }
    let mut result = transform(code, Some(options))?;
    // A step that changed nothing returns no map: the next one maps to the same code.
    let mut composed: Option<String> = None;
    for map in maps.into_iter().chain(result.map.take()) {
        composed = Some(match composed {
            None => map,
            Some(inner) => solid_compile::compose_maps(&map, &inner)
                .ok_or_else(|| Error::from_reason("transform: a pass returned an invalid map"))?,
        });
    }
    result.map = composed;
    Ok(result)
}
