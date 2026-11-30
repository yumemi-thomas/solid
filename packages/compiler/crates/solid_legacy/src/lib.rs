//! Solid's Oxc JSX compiler.
//!
//! The crate exposes two surfaces: the Node/N-API `transform()` interface
//! (behind the default `node` feature) that `@solidjs/compiler`
//! ships, and a host-independent Rust [`compile`] API for embedding the
//! compiler directly. Frontends that build an Oxc AST themselves instead of
//! source text hand it to [`compile_program`], which runs the same back ends.
//!
//! # Stability
//!
//! The Rust API (`compile`, `compile_program`, [`style`], [`CompileOptions`],
//! [`CompileOutput`], [`CompileError`]) is **unstable**. The compiler is pre-1.0 and under
//! active development; this surface carries no semver commitment and may
//! change shape in any release while the compiler churns. Pin an exact
//! revision when embedding it. The Node `transform()` interface remains the
//! supported public contract.

mod compiler;
#[cfg(feature = "node")]
mod config;
#[cfg(feature = "node")]
mod directives;
mod dom;
mod error;
#[cfg(feature = "node")]
mod lazy;
#[cfg(feature = "node")]
mod node_adapter;
#[cfg(feature = "node")]
mod refresh;
mod shared;
#[cfg(feature = "node")]
mod source_names;
mod ssr;
#[cfg(feature = "tsrx")]
mod tsrx;
mod universal;

pub use compiler::{
    CompileOptions, CompileOutput, Generate, Renderer, SourceNames, Syntax, Wrapper, compile,
    compile_program,
};
pub use error::{CompileError, CompileErrorKind};
/// The scoped-CSS engine, which lives in its own crate.
pub use solid_style as style;
#[cfg(feature = "tsrx")]
pub use tsrx::{
    TsrxEmbeddedRegion, TsrxEmbeddedRegionKind, TsrxTypecheckMapping, TsrxTypecheckProjection,
    TsrxTypecheckProjectionOptions, project_tsrx_for_typecheck,
};

#[cfg(feature = "node")]
pub use node_adapter::*;

/// Runs `run` and returns every JSX classification decision it made:
/// `((span start, span end, check_tags), dynamic)`, in order.
///
/// Each decision also gives the node type of the expression asked about, which tells a question
/// about a node a rewrite produced apart from one about the source.
/// Runs `run` and returns every static value a transform read at an identifier: its span, and
/// the string or number (`Value`) or boolean (`Flag`) the binding it saw held.
#[cfg(feature = "trace")]
#[allow(clippy::type_complexity)]
pub fn capture_static_values<T>(run: impl FnOnce() -> T) -> (T, Vec<((u32, u32), StaticLookup)>) {
    let (result, lookups) = shared::bindings::trace::capture(run);
    let lookups = lookups
        .into_iter()
        .map(|(span, lookup)| {
            let lookup = match lookup {
                shared::bindings::trace::Lookup::Value(value) => {
                    StaticLookup::Value(value.map(|value| match value {
                        shared::utils::StaticValue::String(text) => StaticAnswer::String(text),
                        shared::utils::StaticValue::Number(number) => StaticAnswer::Number(number),
                    }))
                }
                shared::bindings::trace::Lookup::Flag(flag) => StaticLookup::Flag(flag),
            };
            (span, lookup)
        })
        .collect();
    (result, lookups)
}

/// Runs `run` and returns every props literal SSR's `hoistProps` considered (inside a function,
/// marked): its span, and the captured names and each method's moved temps when it is hoisted.
#[cfg(feature = "trace")]
#[allow(clippy::type_complexity)]
pub fn capture_props_sites<T>(
    run: impl FnOnce() -> T,
) -> (
    T,
    Vec<((u32, u32), Option<(Vec<String>, Vec<Vec<String>>)>)>,
) {
    ssr::props::trace::capture(run)
}

/// A static value read at an identifier ([`capture_static_values`]).
#[cfg(feature = "trace")]
#[derive(Clone, Debug, PartialEq)]
pub enum StaticLookup {
    Value(Option<StaticAnswer>),
    Flag(Option<bool>),
}

#[cfg(feature = "trace")]
#[derive(Clone, Debug, PartialEq)]
pub enum StaticAnswer {
    String(String),
    Number(f64),
}

#[cfg(feature = "trace")]
#[allow(clippy::type_complexity)]
pub fn capture_classification<T>(
    run: impl FnOnce() -> T,
) -> (T, Vec<((u32, u32, bool), bool, oxc_ast::AstType)>) {
    let (result, decisions) = shared::classify::trace::capture(run);
    let kinds = shared::classify::trace::take_kinds();
    let decisions = decisions
        .into_iter()
        .zip(kinds)
        .map(|((question, dynamic), kind)| (question, dynamic, kind))
        .collect();
    (result, decisions)
}
