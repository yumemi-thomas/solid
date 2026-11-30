//! `transform` with `passes` against the Vite chain it replaces (`solid-diff --passes`).
//!
//! The one call runs lazy, refresh (client only) and the JSX pass on one tree; the chain prints
//! after each pass and parses again. Their code, CSS and errors must be the same bytes, except
//! where the chain's intermediate prints change what the next pass reads. Each such difference
//! is classified here, and each class is checked, not assumed:
//!
//! - **Positions.** Dev locations (`"file:line:column"`), refresh `location`s and error
//!   positions are computed from the code a pass is handed: the source in one call, the code
//!   the previous pass printed in the chain. Where it can, the check traces each of the chain's
//!   positions through the passes' map to the source and requires the one call's.
//! - **Signatures.** Refresh signs a component by hashing it as printed from the code it is
//!   handed. The one call's signatures must be those `transformRefresh` gives the source.
//! - **Comments.** The printer drops comments between JSX attributes and some inside JSX
//!   expression containers, so the chain loses them (and the layout they force on what
//!   follows). Reprinted without comments, the two must be the same.
//! - **Static markers.** One of the comments the chain's print drops can be `/*@static*/`, and
//!   the chain then compiles that expression as dynamic. The one call compiles it as marked, as
//!   `transform` alone does. Counted only when the chain's intermediate code lost a marker.
//!
//! Maps are compared only where the code is the same bytes: every position the chain's composed
//! map maps must map to the same source position in the one call's, or to one on the same line
//! or the next (composing can only land on the nearest position the intermediate code maps).

use crate::tasks::{Chained, refresh_source, vite_chain_composed, vite_one_call};
use crate::{Input, Outcome};

/// How the one call's result relates to the chain's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// The same bytes, maps included.
    Same,
    /// The same code; the maps map every position the chain's maps to the same source position.
    SamePositions,
    /// The same code; the one call's map puts some of the chain's positions elsewhere on the
    /// same source line, or the next: composing maps can only land on the nearest position
    /// the intermediate code maps, the one call maps from the source's own spans.
    NearPositions,
    /// Only dev locations differ, and each of the chain's traces to the one call's.
    TracedLocations,
    /// Only dev locations differ; the trace cannot follow them (a refresh `location` computed
    /// on lazy's printed code, or a segment that starts on another node).
    Locations,
    /// Positions and refresh signatures differ, the one call's being `transformRefresh`'s.
    Signatures,
    /// The same once reprinted without comments.
    Comments,
    /// The chain's intermediate print dropped a `/*@static*/` marker.
    StaticMarker,
    /// The same error, at its position in the source.
    ErrorPosition,
    /// A TSRX source: `passes` are a configuration error, where the chain's lazy and refresh
    /// read it as TypeScript (simplification batch 6).
    TsrxPasses,
    /// Unexplained: the field that differs.
    Differs(&'static str),
}

impl Verdict {
    pub fn explained(self) -> bool {
        !matches!(self, Verdict::Differs(_))
    }
}

/// Both results for one input, and how they relate.
pub struct Compared {
    pub chained: Chained,
    pub single: Outcome,
    pub verdict: Verdict,
}

pub fn compare(input: &Input, ssr: bool) -> Compared {
    let chained = vite_chain_composed(input, ssr);
    let single = vite_one_call(input, ssr);
    let verdict = verdict(input, &chained, &single);
    Compared {
        chained,
        single,
        verdict,
    }
}

fn verdict(input: &Input, chained: &Chained, single: &Outcome) -> Verdict {
    let expected = &chained.outcome;
    if (&expected.css, &expected.css_hash) != (&single.css, &single.css_hash) {
        return Verdict::Differs("css");
    }
    if input.kind == crate::InputKind::Tsrx
        && single.error.as_deref() == Some("`passes` do not apply to TSRX sources")
    {
        return Verdict::TsrxPasses;
    }
    if expected.error != single.error {
        let moved = expected.error.as_deref().map(without_position)
            == single.error.as_deref().map(without_position);
        return if moved {
            Verdict::ErrorPosition
        } else {
            Verdict::Differs("error")
        };
    }
    if expected.code == single.code {
        let agreement = match (&expected.map, &single.map) {
            (a, b) if a == b => return Verdict::Same,
            (Some(a), Some(b)) => map_agreement(a, b),
            _ => None,
        };
        return match agreement {
            Some(agreement) if agreement.other_column + agreement.next_line == 0 => {
                if agreement.elsewhere == 0 {
                    Verdict::SamePositions
                } else {
                    Verdict::Differs("map")
                }
            }
            Some(agreement) if agreement.elsewhere == 0 => Verdict::NearPositions,
            _ => Verdict::Differs("map"),
        };
    }
    let (a, b) = (&expected.code, &single.code);
    if trace_locations(a, b, chained.passes_map.as_deref()) {
        return Verdict::TracedLocations;
    }
    if without_positions(a) == without_positions(b) {
        return Verdict::Locations;
    }
    let refreshed = || signatures(b) == signatures(&refresh_source(input).code);
    if without_signatures(&without_positions(a)) == without_signatures(&without_positions(b)) {
        return if refreshed() {
            Verdict::Signatures
        } else {
            Verdict::Differs("signature")
        };
    }
    let markers = |code: &str| code.matches("@static").count();
    if markers(&chained.passed) < markers(&input.source) {
        return Verdict::StaticMarker;
    }
    let resigned = signatures(a) != signatures(b);
    match (without_comments(a), without_comments(b)) {
        (Some(x), Some(y)) if x == y && (!resigned || refreshed()) => Verdict::Comments,
        _ => Verdict::Differs("code"),
    }
}

/// How the positions two maps of the same code give compare: for each generated position
/// `expected` maps, the source position `actual` gives it through the segment at or before it
/// on its line (how a consumer reads a map).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapAgreement {
    /// The positions `expected` maps.
    pub positions: usize,
    /// Those `actual` maps elsewhere on the same source line.
    pub other_column: usize,
    /// Those `actual` maps to the line before or after.
    pub next_line: usize,
    /// Those `actual` maps farther, or not at all.
    pub elsewhere: usize,
}

pub fn map_agreement(expected: &str, actual: &str) -> Option<MapAgreement> {
    let expected = oxc_sourcemap::SourceMap::from_json_string(expected).ok()?;
    let actual = oxc_sourcemap::SourceMap::from_json_string(actual).ok()?;
    let table = actual.generate_lookup_table();
    let mut agreement = MapAgreement::default();
    for token in expected
        .get_tokens()
        .filter(|token| token.get_source_id().is_some())
    {
        agreement.positions += 1;
        let found = actual
            .lookup_token(&table, token.get_dst_line(), token.get_dst_col())
            .filter(|found| found.get_dst_line() == token.get_dst_line());
        let Some(found) = found else {
            agreement.elsewhere += 1;
            continue;
        };
        let (line, column) = (found.get_src_line(), found.get_src_col());
        if line == token.get_src_line() {
            agreement.other_column += usize::from(column != token.get_src_col());
        } else if line.abs_diff(token.get_src_line()) == 1 {
            agreement.next_line += 1;
        } else {
            agreement.elsewhere += 1;
        }
    }
    Some(agreement)
}

/// The `"<file>:<line>:<column>"` locations of dev output (1-based line, UTF-16 column), as
/// (byte range of `<line>:<column>`, line, column), in order.
fn locations(code: &str) -> Vec<(std::ops::Range<usize>, u32, u32)> {
    let bytes = code.as_bytes();
    // The digits that end at `to`, and their value.
    let digits = |to: usize| {
        let from = bytes[..to]
            .iter()
            .rposition(|byte| !byte.is_ascii_digit())
            .map_or(0, |at| at + 1);
        let value = code[from..to].parse::<u32>().ok()?;
        (from > 0 && bytes[from - 1] == b':').then_some((from - 1, value))
    };
    code.match_indices('"')
        .filter_map(|(end, _)| {
            let (column_colon, column) = digits(end)?;
            let (line_colon, line) = digits(column_colon)?;
            Some((line_colon + 1..end, line, column))
        })
        .collect()
}

/// Whether `chained` and `single` differ only in the numbers of their dev locations, and each of
/// `chained`'s, a position in the code the passes printed, is `single`'s once traced through
/// `passes_map` to the source: the segment at or before it on its line, plus the columns after
/// the segment's start. A position need not start a segment: a JSX location's column is
/// 1-based, one past the `<` its segment starts at.
fn trace_locations(chained: &str, single: &str, passes_map: Option<&str>) -> bool {
    let Some(map) = passes_map.and_then(|map| oxc_sourcemap::SourceMap::from_json_string(map).ok())
    else {
        return false;
    };
    let table = map.generate_lookup_table();
    let (a, b) = (locations(chained), locations(single));
    if a.len() != b.len() {
        return false;
    }
    let mut from = (0, 0);
    for ((range_a, line_a, column_a), (range_b, line_b, column_b)) in a.iter().zip(&b) {
        if chained[from.0..range_a.start] != single[from.1..range_b.start] {
            return false;
        }
        from = (range_a.end, range_b.end);
        if (line_a, column_a) == (line_b, column_b) {
            continue;
        }
        let Some(token) = map.lookup_token(&table, line_a - 1, *column_a) else {
            return false;
        };
        let traced = (
            token.get_src_line() + 1,
            token.get_src_col() + (column_a - token.get_dst_col()),
        );
        if token.get_dst_line() != line_a - 1 || traced != (*line_b, *column_b) {
            return false;
        }
    }
    chained[from.0..] == single[from.1..]
}

/// `code` with the numbers of its dev locations blanked.
fn without_positions(code: &str) -> String {
    let mut blanked = code.to_owned();
    for (range, _, _) in locations(code).into_iter().rev() {
        blanked.replace_range(range, "#");
    }
    blanked
}

/// An error message without its trailing ` (<line>:<column>)`.
fn without_position(error: &str) -> &str {
    match error.rfind(" (") {
        Some(at) if error.ends_with(')') => &error[..at],
        _ => error,
    }
}

/// The refresh `signature: "<hash>"` values of `code`, in order.
fn signatures(code: &str) -> Vec<&str> {
    code.match_indices("signature: \"")
        .filter_map(|(at, matched)| {
            let rest = &code[at + matched.len()..];
            rest.find('"').map(|end| &rest[..end])
        })
        .collect()
}

/// `code` with its refresh signatures blanked.
fn without_signatures(code: &str) -> String {
    let mut blanked = code.to_owned();
    for hash in signatures(code) {
        blanked = blanked.replacen(&format!("signature: \"{hash}\""), "signature: #", 1);
    }
    blanked
}

/// `code` reparsed and printed without comments, positions and signatures blanked. `None` when
/// it does not parse.
fn without_comments(code: &str) -> Option<String> {
    let allocator = oxc_allocator::Allocator::default();
    let document = solid_kernel::Document::new(code, "output.tsx");
    let module = solid_syntax::parse(&allocator, &document).ok()?;
    let printed = oxc_codegen::Codegen::new()
        .with_options(oxc_codegen::CodegenOptions {
            comments: oxc_codegen::CommentOptions::disabled(),
            ..oxc_codegen::CodegenOptions::default()
        })
        .build(&module.program)
        .code;
    Some(without_signatures(&without_positions(&printed)))
}
