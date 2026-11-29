//! The errors' wording. Each starts with `file:line:column` (1-based line, 1-based UTF-16
//! column) of what it is about.

use solid_kernel::location::line_column;
use solid_semantic::server::{
    BroadcastError, CaptureError, Implicit, ServerError, UnsupportedExport, UnsupportedReason,
};

/// `file:line:column` for a byte offset.
fn at(source: &str, filename: &str, offset: u32) -> String {
    let (line, column) = line_column(source, offset);
    format!("{filename}:{line}:{}", column + 1)
}

pub(super) fn error(error: &ServerError, source: &str, filename: &str, directive: &str) -> String {
    match error {
        ServerError::Capture(error) => capture(error, source, filename, directive),
        ServerError::Broadcast(error) => broadcast(error, source, filename),
        ServerError::Export(export) => unsupported_export(export, source, filename, directive),
    }
}

fn capture(error: &CaptureError, source: &str, filename: &str, directive: &str) -> String {
    match error {
        CaptureError::Binding {
            name,
            reference,
            declaration,
            declared_in_function,
        } => {
            let scope_kind = if *declared_in_function {
                "function"
            } else {
                "block"
            };
            format!(
                "{}: server functions cannot capture non-top-level variables: \
                 `{name}` is declared in an enclosing {scope_kind} (at {}). \
                 Server functions may only reference their own parameters and locals, module top-level \
                 bindings, imports, and globals.",
                at(source, filename, reference.start),
                at(source, filename, declaration.start),
            )
        }
        CaptureError::Implicit { name, span } => {
            let (implicit, explanation) = match name {
                Implicit::This => (
                    "this",
                    "where `this` is undefined. Pass the value in as a parameter instead",
                ),
                Implicit::Arguments => (
                    "arguments",
                    "where `arguments` does not exist. Declare a rest parameter instead",
                ),
            };
            format!(
                "{}: server functions cannot capture `{implicit}` from an \
                 enclosing function: this one is an arrow, so it is extracted to module top level \
                 {explanation}.",
                at(source, filename, span.start),
            )
        }
        CaptureError::Method { name, span } => format!(
            "{}: a \"{directive}\" directive has no effect on a method: \
             {name} is not extracted, so its body would still run wherever it is called, \
             including in the browser. Assign a function to a property instead.",
            at(source, filename, span.start),
        ),
    }
}

fn broadcast(error: &BroadcastError, source: &str, filename: &str) -> String {
    match error {
        BroadcastError::RequestRead { span, what } => format!(
            "{}: a broadcast() answer cannot {what}. The \
             answer is shared by every caller with the same arguments, but this \
             runs per caller, so every viewer would get the first caller's. Build \
             it from the arguments, or make the server function a generator \
             (`async function*`), which runs once for everyone.",
            at(source, filename, span.start),
        ),
        BroadcastError::AnswerRead {
            name,
            span,
            declared_at,
        } => format!(
            "{}: a broadcast() answer cannot read `{name}` from \
             its server function's body (declared at {}). \
             The answer is shared by every caller with the same arguments, but the body \
             runs per caller, so every viewer would get the first caller's. Build it from \
             the arguments in the returned expression, or make the server function a \
             generator (`async function*`), which runs once for everyone. To gate the \
             answer on it, use an early return (`if (!{name}) return null;`) instead of \
             reading it in the returned expression.",
            at(source, filename, span.start),
            at(source, filename, *declared_at),
        ),
        BroadcastError::RenderRead {
            name,
            span,
            declared_at,
        } => format!(
            "{}: a broadcast() render cannot read `{name}` from \
             its server function's body (declared at {}). \
             The render is shared by every caller with the same arguments, but the body \
             runs per caller, so it would show the first caller's value to everyone. Read \
             it inside the returned component, or pass it in as an argument.",
            at(source, filename, span.start),
            at(source, filename, *declared_at),
        ),
    }
}

/// The client build of a directive module is rebuilt from its server-function exports alone,
/// so an export the pass cannot trace would be missing from it.
fn unsupported_export(
    export: &UnsupportedExport,
    source: &str,
    filename: &str,
    directive: &str,
) -> String {
    let (clause, hint) = match &export.reason {
        UnsupportedReason::ReExport { source } => (
            format!("is re-exported from \"{source}\""),
            "Re-export it from a module without the directive.",
        ),
        UnsupportedReason::Declaration { kind } => (
            format!("is {kind} declaration"),
            "Move it to a module without the directive.",
        ),
        UnsupportedReason::NoInitializer => (
            "is declared without an initializer".to_owned(),
            "Give it an initializer, or move it to a module without the directive.",
        ),
        UnsupportedReason::DestructuringPattern => (
            "is bound by a destructuring pattern".to_owned(),
            "Export a single initialized binding instead.",
        ),
        UnsupportedReason::NotABinding => (
            "does not resolve to a top-level binding with an initializer".to_owned(),
            "Move it to a module without the directive.",
        ),
    };
    format!(
        "{}: a \"{directive}\" module can only export server \
         functions: `{name}` {clause}. The client build of this module is rebuilt from \
         its server-function exports alone, so this export would be missing from it. {hint}",
        at(source, filename, export.span.start),
        name = export.name,
    )
}
