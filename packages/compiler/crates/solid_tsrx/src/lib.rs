//! The TSRX frontend that legacy and the rebuild share: the parser engine's call and its
//! diagnostics, the tape walker ([`tape`]), the compiler-owned semantic IR ([`semantic`]), and
//! the lowering of the IR and the parser's scaffold to an oxc tree ([`leaf`], [`lower`],
//! [`spans`]; legacy adds its template and scoped-style passes).
//!
//! `tsrx_parser_engine` (the community oxc-tsrx project, pinned by revision) parses; its tape
//! is revision-neutral, so no oxc types cross the boundary. Every failure is a parse error
//! whose message legacy reports as it is: the engine's first diagnostic, or the IR's, with its
//! `(line:column)`.

mod build;
pub mod leaf;
pub mod lower;
pub mod semantic;
pub mod spans;
pub mod style_projection;
pub mod tape;

use tsrx_parser_engine::{
    TsrxParseOptions, TsrxParseRecovery, TsrxParseRequest, TsrxParseResult, TsrxUtf16ParseRequest,
    parse_tsrx_utf16_with_options, parse_tsrx_with_options,
};
use tsrx_tape_schema::{CoordinateDomain, ParseCompleteness, RecordIndex, ValueRef};

/// A TSRX module the frontend rejects: the message as legacy reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontendError {
    pub kind: FrontendErrorKind,
    pub message: String,
}

/// The stage legacy files a frontend error under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontendErrorKind {
    /// The engine, the IR or the scaffold parse rejects the module.
    Parse,
    /// The lowering cannot build the tree.
    Transform,
}

impl FrontendError {
    /// A parse error.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            kind: FrontendErrorKind::Parse,
            message: message.into(),
        }
    }

    /// A lowering error.
    pub fn transform(message: impl Into<String>) -> Self {
        Self {
            kind: FrontendErrorKind::Transform,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for FrontendError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for FrontendError {}

/// Parses a module for compiling: a complete parse or the first diagnostic.
pub fn parse_tape(
    source: &str,
    filename: &str,
) -> Result<tsrx_tape_schema::FlatTape, FrontendError> {
    let options = TsrxParseOptions {
        filename,
        include_ts_fields: true,
        ..TsrxParseOptions::default()
    };

    take_parse_tape(source, parse_source(source, options)?, false)
}

/// Parses a module for tooling (editor recovery allowed); whether it recovered.
pub fn parse_tooling_tape(
    source: &str,
    filename: &str,
) -> Result<(tsrx_tape_schema::FlatTape, bool), FrontendError> {
    let options = TsrxParseOptions {
        filename,
        include_ts_fields: true,
        recovery: TsrxParseRecovery::Editor,
        ..TsrxParseOptions::default()
    };
    let result = parse_source(source, options)?;
    let recovered = result.status == ParseCompleteness::Recovered;
    Ok((take_parse_tape(source, result, true)?, recovered))
}

fn take_parse_tape(
    source: &str,
    result: TsrxParseResult,
    allow_recovered: bool,
) -> Result<tsrx_tape_schema::FlatTape, FrontendError> {
    if result.status != ParseCompleteness::Complete
        && (!allow_recovered || result.status != ParseCompleteness::Recovered)
    {
        return Err(first_diagnostic_error(source, &result));
    }
    let mut tape = result
        .program
        .ok_or_else(|| FrontendError::new("TSRX parse returned no program"))?;

    if result.coordinate_domain == CoordinateDomain::OriginalUtf16Units {
        rebase_utf16_spans(source, &mut tape).map_err(FrontendError::new)?;
    }
    Ok(tape)
}

/// Lowers a complete tape to the semantic IR.
pub fn lower_semantic<'t>(
    source: &str,
    tape: &'t tsrx_tape_schema::FlatTape,
) -> Result<semantic::SolidTsrxModule<'t>, FrontendError> {
    let root = tape::Node::root(tape)
        .ok_or_else(|| FrontendError::new("TSRX parse produced no program"))?;
    semantic::lower(root).map_err(|error| {
        let (line, column) = line_column(source, error.start);
        FrontendError::new(format!("{} ({line}:{column})", error.message))
    })
}

/// Lowers a recovered tape to the semantic IR (a missing render allowed).
pub fn lower_recovered_semantic<'t>(
    source: &str,
    tape: &'t tsrx_tape_schema::FlatTape,
) -> Result<semantic::SolidTsrxModule<'t>, FrontendError> {
    let root = tape::Node::root(tape)
        .ok_or_else(|| FrontendError::new("TSRX parse produced no program"))?;
    semantic::lower_recovered(root).map_err(|error| {
        let (line, column) = line_column(source, error.start);
        FrontendError::new(format!("{} ({line}:{column})", error.message))
    })
}

/// Runs the engine: the ASCII route, or the exact UTF-16 one.
pub fn parse_source(
    source: &str,
    options: TsrxParseOptions<'_>,
) -> Result<TsrxParseResult, FrontendError> {
    if source.is_ascii() {
        return parse_tsrx_with_options(&TsrxParseRequest { source }, options)
            .map_err(|error| FrontendError::new(format!("TSRX parse failed: {error:?}")));
    }
    // The canonical route is ASCII-only; non-ASCII sources go through the
    // exact-UTF-16 route and their spans are rebased to UTF-8 bytes below.
    let units: Vec<u16> = source.encode_utf16().collect();
    parse_tsrx_utf16_with_options(&TsrxUtf16ParseRequest { source: &units }, options)
        .map_err(|error| FrontendError::new(format!("TSRX parse failed: {error:?}")))
}

/// Rewrite every `start`/`end` field in the tape from UTF-16 code units to
/// UTF-8 byte offsets, so the projection can splice authored bytes directly.
pub fn rebase_utf16_spans(
    source: &str,
    tape: &mut tsrx_tape_schema::FlatTape,
) -> Result<(), String> {
    // Prefix table: UTF-16 unit index → UTF-8 byte offset.
    let mut unit_to_byte: Vec<u32> = Vec::new();
    for (byte_offset, ch) in source.char_indices() {
        for _ in 0..ch.len_utf16() {
            unit_to_byte.push(byte_offset as u32);
        }
    }
    unit_to_byte.push(source.len() as u32);

    let convert = |units: u32| -> Result<u32, String> {
        unit_to_byte
            .get(units as usize)
            .copied()
            .ok_or_else(|| format!("TSRX span offset {units} exceeds the source length"))
    };

    let object_count = tape.object_count() as u32;
    for object in 0..object_count {
        let object = RecordIndex::new(object);
        for name in ["start", "end"] {
            let Some(field) = tape.field_index(object, name) else {
                continue;
            };
            let Some(value) = tape.field_value(field) else {
                continue;
            };
            let Some(units) = tape.scalar_u32(value) else {
                continue;
            };
            tape.set_field_value(field, ValueRef::inline_u32(convert(units)?))
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn first_diagnostic_error(source: &str, result: &TsrxParseResult) -> FrontendError {
    let table = &result.errors;
    let Some(record) = table.records().first() else {
        return FrontendError::new("TSRX parse failed without diagnostics");
    };
    let message = table
        .string(record.message)
        .unwrap_or("TSRX parse failed")
        .to_string();
    let start = table
        .labels(record.labels)
        .and_then(|labels| {
            labels
                .iter()
                .find(|label| label.primary)
                .or_else(|| labels.first())
        })
        .map(|label| label.span.start);
    match start {
        Some(start) => {
            // Failed parses report in the authored domain of the used route;
            // for the UTF-16 route the offset is in code units, close enough
            // for a line/column computed over chars.
            let (line, column) = if result.coordinate_domain == CoordinateDomain::OriginalUtf16Units
            {
                line_column_utf16(source, start)
            } else {
                line_column(source, start)
            };
            FrontendError::new(format!("{message} ({line}:{column})"))
        }
        None => FrontendError::new(message),
    }
}

/// 1-based line and 0-based column for a UTF-8 byte offset (ESTree `loc`
/// convention, matching the Babel frontend's error suffix).
pub fn line_column(source: &str, offset: u32) -> (u32, u32) {
    let offset = (offset as usize).min(source.len());
    let mut line = 1;
    let mut line_start = 0;
    let mut chars = source[..offset].char_indices().peekable();
    while let Some((position, ch)) = chars.next() {
        let next = match ch {
            '\r' => {
                if chars.peek().is_some_and(|(_, next)| *next == '\n') {
                    let (next_position, next) = chars.next().expect("peeked line feed");
                    next_position + next.len_utf8()
                } else {
                    position + ch.len_utf8()
                }
            }
            '\n' | '\u{2028}' | '\u{2029}' => position + ch.len_utf8(),
            _ => continue,
        };
        line += 1;
        line_start = next;
    }
    let column = source[line_start..offset].encode_utf16().count() as u32;
    (line, column)
}

fn line_column_utf16(source: &str, offset_units: u32) -> (u32, u32) {
    let mut units = 0u32;
    for (byte_offset, ch) in source.char_indices() {
        if units >= offset_units {
            return line_column(source, byte_offset as u32);
        }
        units += ch.len_utf16() as u32;
    }
    line_column(source, source.len() as u32)
}

#[cfg(test)]
mod diagnostic_position_tests {
    use super::{line_column, line_column_utf16};

    #[test]
    fn diagnostic_offsets_match_at_character_boundaries() {
        for terminator in ["\n", "\r", "\r\n", "\u{2028}", "\u{2029}"] {
            let source = format!("é🚀{terminator}a🚀z");
            let next_line = "é🚀".len() + terminator.len();
            for (byte, expected) in [
                (0, (1, 0)),
                (2, (1, 1)),
                (6, (1, 3)),
                (next_line, (2, 0)),
                (next_line + 1, (2, 1)),
                (next_line + 5, (2, 3)),
                (source.len(), (2, 4)),
            ] {
                assert!(source.is_char_boundary(byte));
                let units = source[..byte].encode_utf16().count() as u32;
                assert_eq!(
                    line_column(&source, byte as u32),
                    expected,
                    "byte {byte}, {terminator:?}"
                );
                assert_eq!(
                    line_column_utf16(&source, units),
                    expected,
                    "UTF-16 {units}, {terminator:?}"
                );
            }
        }
        assert_eq!(line_column("a\r\nb", 2), (2, 0));
        assert_eq!(line_column_utf16("a\r\nb", 2), (2, 0));
        assert_eq!(line_column("", 0), (1, 0));
    }
}
