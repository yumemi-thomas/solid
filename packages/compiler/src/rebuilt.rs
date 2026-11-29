//! The rebuilt pipeline behind the napi option and result types.

use napi::{Error, Result};
use solid_legacy::{TransformLazyOptions, TransformResult};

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
