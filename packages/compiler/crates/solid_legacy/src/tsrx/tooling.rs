//! Host-independent TSRX projection for typecheck and editor tooling.
//!
//! Legacy's frontend projects the authored TSRX to TSX; `solid_tsrx_typecheck` turns that
//! projection into the typecheckable TSX and its maps. This backend ends at projected TSX. It
//! intentionally does not contain host mappings or run Solid's DOM, SSR, or universal
//! transforms.

use solid_tsrx_typecheck::{EmbeddedSpan, ProjectedTsx};
pub use solid_tsrx_typecheck::{
    TsrxEmbeddedRegion, TsrxEmbeddedRegionKind, TsrxTypecheckMapping, TsrxTypecheckProjection,
    TsrxTypecheckProjectionOptions,
};

use super::{Projection, run_tooling_frontend, semantic::EmbeddedKind};
use crate::CompileError;

/// Project authored TSRX into valid TSX for typechecking tools.
///
/// This unstable API shares the compiler-owned semantic IR with
/// [`crate::compile`], then deliberately emits and parses an independently
/// typecheckable TSX projection for TypeScript-based tooling.
pub fn project_tsrx_for_typecheck(
    source: &str,
    options: &TsrxTypecheckProjectionOptions,
) -> Result<TsrxTypecheckProjection, CompileError> {
    let filename = options.filename.as_deref().unwrap_or("input.tsrx");
    let Projection {
        text,
        css,
        css_hash,
        embedded_regions,
        source_map,
    } = run_tooling_frontend(source, filename, true)?;
    let embedded = embedded_regions
        .iter()
        .map(|region| EmbeddedSpan {
            kind: match region.kind {
                EmbeddedKind::Css => TsrxEmbeddedRegionKind::Css,
                EmbeddedKind::Script => TsrxEmbeddedRegionKind::Script,
            },
            start: region.span.start,
            end: region.span.end,
        })
        .collect::<Vec<_>>();
    let projected = ProjectedTsx {
        text: &text,
        map: &source_map,
        css,
        css_hash,
        embedded: &embedded,
    };
    solid_tsrx_typecheck::typecheck_tsx(source, filename, projected).map_err(|diagnostic| {
        match diagnostic.code {
            "solid/parse" => CompileError::parse(diagnostic.message),
            _ => CompileError::transform(diagnostic.message),
        }
    })
}
