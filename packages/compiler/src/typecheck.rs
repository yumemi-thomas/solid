//! The `projectTsrxForTypecheck` export: legacy's frontend projects the TSRX, and
//! `solid_tsrx_typecheck` builds the typecheckable TSX and converts its offsets to UTF-16.

use napi::{Error, Result};
use napi_derive::napi;

#[napi(object)]
#[derive(Default)]
pub struct ProjectTsrxForTypecheckOptions {
    pub filename: Option<String>,
}

#[napi(object)]
pub struct TsrxTypecheckEmbeddedRegion {
    pub kind: String,
    /// Authored JavaScript string offset in UTF-16 code units.
    pub start: u32,
    /// Authored JavaScript string offset in UTF-16 code units.
    pub end: u32,
    pub content: String,
}

#[napi(object)]
pub struct TsrxTypecheckMapping {
    /// Authored JavaScript string offset in UTF-16 code units.
    pub source_start: u32,
    /// Generated JavaScript string offset in UTF-16 code units.
    pub generated_start: u32,
    pub source_length: u32,
    pub generated_length: u32,
}

#[napi(object)]
pub struct TsrxTypecheckProjectionResult {
    pub code: String,
    pub map: String,
    pub mappings: Vec<TsrxTypecheckMapping>,
    pub css: String,
    pub css_hash: Option<String>,
    pub embedded_regions: Vec<TsrxTypecheckEmbeddedRegion>,
}

/// Experimental host-independent TSRX projection for typechecking tools.
#[napi]
pub fn project_tsrx_for_typecheck(
    code: String,
    options: Option<ProjectTsrxForTypecheckOptions>,
) -> Result<TsrxTypecheckProjectionResult> {
    let options = options.unwrap_or_default();
    let output = solid_legacy::project_tsrx_for_typecheck(
        &code,
        &solid_tsrx_typecheck::TsrxTypecheckProjectionOptions {
            filename: options.filename,
        },
    )
    .map_err(|error| Error::from_reason(error.to_string()))?;
    let output =
        solid_tsrx_typecheck::utf16::to_utf16(&code, output).map_err(Error::from_reason)?;
    Ok(TsrxTypecheckProjectionResult {
        code: output.code,
        map: output.map,
        mappings: output
            .mappings
            .into_iter()
            .map(|mapping| TsrxTypecheckMapping {
                source_start: mapping.source_start,
                generated_start: mapping.generated_start,
                source_length: mapping.source_length,
                generated_length: mapping.generated_length,
            })
            .collect(),
        css: output.css,
        css_hash: output.css_hash,
        embedded_regions: output
            .embedded_regions
            .into_iter()
            .map(|region| TsrxTypecheckEmbeddedRegion {
                kind: region.kind.into(),
                start: region.start,
                end: region.end,
                content: region.content,
            })
            .collect(),
    })
}
