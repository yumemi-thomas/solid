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

mod lower;
mod project;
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

pub use solid_tsrx::spans::clear_generated_spans;
