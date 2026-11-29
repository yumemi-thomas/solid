//! The projection in UTF-16 code units, for a host whose strings are UTF-16 (the Node adapter).

use crate::{TsrxEmbeddedRegionKind, TsrxTypecheckProjection};

/// An exact mapping in UTF-16 code units. A range has a length on each side, since the same text
/// can span a different number of units than bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mapping {
    /// Authored string offset in UTF-16 code units.
    pub source_start: u32,
    /// Generated string offset in UTF-16 code units.
    pub generated_start: u32,
    pub source_length: u32,
    pub generated_length: u32,
}

/// An embedded region in UTF-16 code units.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmbeddedRegion {
    /// `"css"` or `"script"`.
    pub kind: &'static str,
    /// Authored string offset in UTF-16 code units.
    pub start: u32,
    /// Authored string offset in UTF-16 code units.
    pub end: u32,
    pub content: String,
}

/// [`TsrxTypecheckProjection`] with every offset in UTF-16 code units.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Projection {
    pub code: String,
    pub map: String,
    pub mappings: Vec<Mapping>,
    pub css: String,
    pub css_hash: Option<String>,
    pub embedded_regions: Vec<EmbeddedRegion>,
}

/// Converts the byte offsets of `output`, a projection of `source`, to UTF-16 code units.
pub fn to_utf16(source: &str, output: TsrxTypecheckProjection) -> Result<Projection, String> {
    let source_mapping_endpoints = output
        .mappings
        .iter()
        .flat_map(|mapping| [mapping.source_start, mapping.source_start + mapping.length])
        .collect::<Vec<_>>();
    let generated_mapping_endpoints = output
        .mappings
        .iter()
        .flat_map(|mapping| {
            [
                mapping.generated_start,
                mapping.generated_start + mapping.length,
            ]
        })
        .collect::<Vec<_>>();
    let source_mapping_utf16 = utf16_offsets(source, &source_mapping_endpoints)?;
    let generated_mapping_utf16 = utf16_offsets(&output.code, &generated_mapping_endpoints)?;
    let mappings = source_mapping_utf16
        .as_chunks::<2>()
        .0
        .iter()
        .zip(generated_mapping_utf16.as_chunks::<2>().0)
        .map(|(source, generated)| Mapping {
            source_start: source[0],
            generated_start: generated[0],
            source_length: source[1] - source[0],
            generated_length: generated[1] - generated[0],
        })
        .collect();
    let endpoints = output
        .embedded_regions
        .iter()
        .flat_map(|region| [region.start, region.end])
        .collect::<Vec<_>>();
    let utf16_endpoints = utf16_offsets(source, &endpoints)?;
    let embedded_regions = output
        .embedded_regions
        .into_iter()
        .zip(utf16_endpoints.as_chunks::<2>().0)
        .map(|(region, offsets)| {
            let kind = match region.kind {
                TsrxEmbeddedRegionKind::Css => "css",
                TsrxEmbeddedRegionKind::Script => "script",
            };
            EmbeddedRegion {
                kind,
                start: offsets[0],
                end: offsets[1],
                content: region.content,
            }
        })
        .collect();
    Ok(Projection {
        code: output.code,
        map: output.source_map,
        mappings,
        css: output.css,
        css_hash: output.css_hash,
        embedded_regions,
    })
}

fn utf16_offsets(source: &str, byte_offsets: &[u32]) -> Result<Vec<u32>, String> {
    let mut indexed = byte_offsets.iter().copied().enumerate().collect::<Vec<_>>();
    indexed.sort_unstable_by_key(|(_, offset)| *offset);
    let mut converted = vec![0; byte_offsets.len()];
    let mut byte = 0usize;
    let mut utf16 = 0usize;
    for (index, target) in indexed {
        let target = target as usize;
        if target > source.len() {
            return Err("TSRX embedded region exceeds the source length".into());
        }
        while byte < target {
            let character = source[byte..]
                .chars()
                .next()
                .ok_or_else(|| "TSRX embedded region exceeds the source".to_string())?;
            byte += character.len_utf8();
            utf16 += character.len_utf16();
        }
        if byte != target {
            return Err("TSRX embedded region is not on a UTF-8 boundary".into());
        }
        converted[index] = u32::try_from(utf16)
            .map_err(|_| "TSRX embedded region exceeds the N-API offset range".to_string())?;
    }
    Ok(converted)
}
