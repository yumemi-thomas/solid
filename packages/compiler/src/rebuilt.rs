//! The rebuilt pipeline behind the napi option and result types.

use napi::{Error, Result};
use solid_legacy::{
    TransformLazyOptions, TransformRefreshOptions, TransformResult, TransformSourceNamesOptions,
};

fn to_napi(output: solid_compile::Output) -> TransformResult {
    TransformResult {
        code: output.code,
        map: output.map,
        css: None,
        css_hash: None,
    }
}

fn error(diagnostic: solid_compile::Diagnostic) -> Error {
    Error::from_reason(diagnostic.message)
}

pub fn transform_lazy(
    code: &str,
    options: Option<&TransformLazyOptions>,
) -> Result<TransformResult> {
    let options = solid_compile::LazyOptions {
        filename: options.and_then(|o| o.filename.as_deref()),
        source_map: options.and_then(|o| o.source_map).unwrap_or(false),
    };
    solid_compile::transform_lazy(code, &options)
        .map(to_napi)
        .map_err(error)
}

pub fn transform_refresh(
    code: &str,
    options: Option<&TransformRefreshOptions>,
) -> Result<TransformResult> {
    let bundler = match options.and_then(|o| o.bundler.as_deref()) {
        None | Some("standard") => solid_compile::Bundler::Standard,
        Some("vite") => solid_compile::Bundler::Vite,
        Some(other) => {
            return Err(Error::from_reason(format!(
                "transformRefresh `bundler` option must be \"vite\" or \"standard\", got {other:?}"
            )));
        }
    };
    if options.and_then(|o| o.jsx) == Some(true) {
        return Err(Error::from_reason(
            "transformRefresh does not support `jsx: true` (JSX-granularity mode); pass `jsx: false` like vite-plugin-solid does",
        ));
    }
    let options = solid_compile::RefreshOptions {
        filename: options.and_then(|o| o.filename.as_deref()),
        bundler,
        fix_render: options.and_then(|o| o.fix_render).unwrap_or(true),
        granular: options.and_then(|o| o.granular).unwrap_or(true),
        import_source: options.and_then(|o| o.import_source.as_deref()),
        source_map: options.and_then(|o| o.source_map).unwrap_or(false),
    };
    solid_compile::transform_refresh(code, &options)
        .map(to_napi)
        .map_err(error)
}

pub fn transform_source_names(
    code: &str,
    options: Option<&TransformSourceNamesOptions>,
) -> Result<TransformResult> {
    let options = solid_compile::SourceNamesOptions {
        filename: options.and_then(|o| o.filename.as_deref()),
        locations: options.and_then(|o| o.locations).unwrap_or(true),
        root: options.and_then(|o| o.root.as_deref()),
        source_map: options.and_then(|o| o.source_map).unwrap_or(false),
    };
    solid_compile::transform_source_names(code, &options)
        .map(to_napi)
        .map_err(error)
}
