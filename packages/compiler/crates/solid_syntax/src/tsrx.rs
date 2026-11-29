//! TSRX sources, through the frontend legacy shares (`solid_tsrx`).
//!
//! As built (slice S2): the frontend's checks only. A module the engine or the semantic IR
//! rejects fails with legacy's message; a module they accept is not lowered yet.

use oxc_span::Span;
use solid_kernel::Diagnostic;

/// Runs the TSRX engine and lowers its tape to the semantic IR, as legacy's frontend does
/// before anything else: the error legacy reports, if either rejects the module.
pub fn check(source: &str, filename: Option<&str>) -> Result<(), Diagnostic> {
    let error = |error: solid_tsrx::FrontendError| {
        Diagnostic::error("solid/parse", Span::default(), error.message)
    };
    let tape = solid_tsrx::parse_tape(source, filename.unwrap_or("input.tsrx")).map_err(error)?;
    solid_tsrx::lower_semantic(source, &tape).map_err(error)?;
    Ok(())
}
