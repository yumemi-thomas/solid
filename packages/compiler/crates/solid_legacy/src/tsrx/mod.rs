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

pub use solid_tsrx_typecheck::{
    TsrxEmbeddedRegion, TsrxEmbeddedRegionKind, TsrxTypecheckMapping, TsrxTypecheckProjection,
    TsrxTypecheckProjectionOptions,
};

use crate::error::CompileError;

/// Project authored TSRX into valid TSX for typechecking tools.
///
/// This unstable API shares the compiler-owned semantic IR with [`crate::compile`], then
/// deliberately emits and parses an independently typecheckable TSX projection for
/// TypeScript-based tooling. The projection lives in `solid_tsrx_typecheck`.
pub fn project_tsrx_for_typecheck(
    source: &str,
    options: &TsrxTypecheckProjectionOptions,
) -> Result<TsrxTypecheckProjection, CompileError> {
    Ok(solid_tsrx_typecheck::project_tsrx_for_typecheck(
        source, options,
    )?)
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
