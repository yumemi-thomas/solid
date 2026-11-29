//! TSRX syntax frontend (feature `tsrx`).
//!
//! Routes `.tsrx` sources through `tsrx_parser_engine` (the community
//! `oxc-tsrx` project, pinned by revision — the only TSRX grammar authority
//! on the Rust side), lowers parser interchange into compiler-owned typed
//! Solid TSRX semantic IR, and lowers that IR directly to the crate's Oxc
//! AST. Bindings pass through as authored — nothing is rewritten after the
//! lowering. The desugaring contract is frozen by
//! `@solidjs/babel-plugin/src/tsrx/desugar.ts` and its fixture corpus; both
//! frontends must lower identically.

mod leaf;
mod lower;
mod names;
mod project;
mod source_map;
mod spans;
mod style_projection;
mod tooling;

// The engine call, the tape walker and the semantic IR live in `solid_tsrx`, which the rebuild
// shares.
use solid_tsrx::{
    line_column, lower_recovered_semantic, lower_semantic, parse_tape, parse_tooling_tape,
};
pub(crate) use solid_tsrx::{semantic, tape};

pub use project::Projection;
pub use tooling::{
    TsrxEmbeddedRegion, TsrxEmbeddedRegionKind, TsrxTypecheckMapping, TsrxTypecheckProjection,
    TsrxTypecheckProjectionOptions, project_tsrx_for_typecheck,
};

use crate::error::CompileError;

pub(crate) fn run_tooling_frontend(
    source: &str,
    filename: &str,
    source_maps: bool,
) -> Result<Projection, CompileError> {
    let (tape, recovered) = parse_tooling_tape(source, filename)?;
    let semantic = if recovered {
        lower_recovered_semantic(source, &tape)?
    } else {
        lower_semantic(source, &tape)?
    };
    project_semantic(source, filename, &semantic, source_maps)
}

pub(crate) fn run_compiler_frontend<'a>(
    allocator: &'a oxc_allocator::Allocator,
    source: &str,
    filename: Option<&str>,
) -> Result<lower::DirectLowered<'a>, CompileError> {
    let filename = filename.unwrap_or("input.tsrx");
    let tape = parse_tape(source, filename)?;
    let semantic = lower_semantic(source, &tape)?;
    let styles = style_projection::plan(source, filename, &semantic)
        .map_err(|error| project_error(source, error))?;
    lower::lower(allocator, source, &semantic, &styles)
}

fn project_semantic(
    source: &str,
    filename: &str,
    semantic: &semantic::SolidTsrxModule<'_>,
    source_maps: bool,
) -> Result<Projection, CompileError> {
    project::project(source, filename, semantic, source_maps)
        .map_err(|error| project_error(source, error))
}

fn project_error(source: &str, error: project::ProjectError) -> CompileError {
    let (line, column) = line_column(source, error.start);
    CompileError::parse(format!("{} ({line}:{column})", error.message))
}

pub use spans::clear_generated_spans;

/// Parse compiler-projected TSX for the explicit tooling path.
pub(crate) fn parse_projected_tsx<'a>(
    allocator: &'a oxc_allocator::Allocator,
    projection: &'a Projection,
) -> Result<oxc_ast::ast::Program<'a>, CompileError> {
    let parsed = oxc_parser::Parser::new(allocator, &projection.text, oxc_span::SourceType::tsx())
        .with_options(oxc_parser::ParseOptions {
            preserve_parens: false,
            ..oxc_parser::ParseOptions::default()
        })
        .parse();
    if let Some(error) = crate::shared::parser::first_parser_error(parsed.diagnostics) {
        return Err(CompileError::parse(error));
    }
    Ok(parsed.program)
}

/// Compose codegen's projected-TSX source map back to authored TSRX.
pub fn compose_source_map(
    intermediate: &oxc_sourcemap::SourceMap<'_>,
    projection: &Projection,
    authored_source: &str,
    filename: &str,
) -> String {
    source_map::compose(
        intermediate,
        &projection.source_map,
        &projection.text,
        authored_source,
        filename,
    )
}
