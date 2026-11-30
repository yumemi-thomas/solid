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

mod project;
mod tooling;

// The engine call, the tape walker and the semantic IR live in `solid_tsrx`, which the rebuild
// shares.
use solid_tsrx::{line_column, lower_recovered_semantic, lower_semantic, parse_tooling_tape};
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
) -> Result<solid_tsrx::lower::DirectLowered<'a>, CompileError> {
    // The lowering, from the engine to the scoped styles, lives in `solid_tsrx`, which the
    // rebuild shares.
    Ok(solid_tsrx::lower::frontend(allocator, source, filename)?)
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

#[cfg(test)]
mod tests {
    use oxc_allocator::Allocator;

    #[test]
    fn preserves_codegen_comment_contract() {
        let source = "/*! license */ export function F(items) @{ const local = /* @__PURE__ */ factory(); @for(const item of items; key(/* key */ item.id)) { <div>{local}</div> } }";
        let allocator = Allocator::default();
        let lowered =
            super::run_compiler_frontend(&allocator, source, Some("comment.tsrx")).unwrap();
        assert_eq!(lowered.program.comments.len(), 3);
        let output = crate::compile(
            source,
            &crate::CompileOptions {
                filename: Some("comment.tsrx".into()),
                source_map: true,
                ..crate::CompileOptions::default()
            },
        )
        .unwrap();
        assert!(output.code.contains("license"), "{}", output.code);
    }

    #[test]
    fn codegen_comments_use_authored_utf8_offsets() {
        for generate in [
            crate::Generate::Dom,
            crate::Generate::Ssr,
            crate::Generate::Universal,
        ] {
            for value in ["🚀", "x🚀x", "é", "abcd"] {
                let source = format!(
                    "export function F(items, ready) @{{ @for(const item of items; key(item.id + \"{value}\")) {{ <div/> }} }}"
                );
                let result = std::panic::catch_unwind(|| {
                    crate::compile(
                        &source,
                        &crate::CompileOptions {
                            filename: Some("comments.tsrx".into()),
                            generate,
                            source_map: true,
                            ..crate::CompileOptions::default()
                        },
                    )
                });
                let output = result
                    .expect("codegen must not panic on authored UTF-8")
                    .expect("valid TSRX");
                let allocator = Allocator::default();
                let parsed =
                    oxc_parser::Parser::new(&allocator, &output.code, oxc_span::SourceType::mjs())
                        .parse();
                assert!(
                    parsed.diagnostics.is_empty(),
                    "invalid generated JS: {}",
                    output.code
                );
            }
        }
    }
}
