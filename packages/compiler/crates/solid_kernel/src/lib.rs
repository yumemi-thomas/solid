//! Documents, spans, diagnostics and printing: the vocabulary every other crate shares. It knows
//! nothing about Solid.

pub mod hash;
pub mod location;
pub mod names;

pub use names::{Import, Imports, Names};
pub use oxc_span::{SourceType, Span};

/// One source file.
pub struct Document<'s> {
    pub source: &'s str,
    /// The name the host gave; decides the dialect and appears in diagnostics.
    pub path: &'s str,
}

impl<'s> Document<'s> {
    pub fn new(source: &'s str, path: &'s str) -> Self {
        Self { source, path }
    }

    pub fn text(&self, span: Span) -> &'s str {
        &self.source[span.start as usize..span.end as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable identifier, such as `solid/parse`.
    pub code: &'static str,
    pub severity: Severity,
    pub span: Span,
    pub message: String,
}

impl Diagnostic {
    pub fn error(code: &'static str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Error,
            span,
            message: message.into(),
        }
    }

    pub fn warning(code: &'static str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Warning,
            span,
            message: message.into(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Diagnostics(Vec<Diagnostic>);

impl Diagnostics {
    pub fn push(&mut self, diagnostic: Diagnostic) {
        self.0.push(diagnostic);
    }

    pub fn has_errors(&self) -> bool {
        self.0.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.0.iter()
    }

    pub fn into_vec(self) -> Vec<Diagnostic> {
        self.0
    }
}

/// Printed code, with its source map as JSON when one was asked for.
pub struct Printed {
    pub code: String,
    pub map: Option<String>,
}

/// Prints a program once. `source_map_path` names the source in the map; `None` prints no map.
pub fn print(program: &oxc_ast::ast::Program<'_>, source_map_path: Option<&str>) -> Printed {
    let build = oxc_codegen::Codegen::new()
        .with_options(oxc_codegen::CodegenOptions {
            source_map_path: source_map_path.map(std::path::PathBuf::from),
            ..oxc_codegen::CodegenOptions::default()
        })
        .build(program);
    Printed {
        code: build.code,
        map: build.map.map(|map| map.to_json_string()),
    }
}

/// The map of two transforms run one after the other: `outer` maps the final code to the code
/// `inner` produced, which `inner` maps to the sources. Each mapped position of `outer` takes
/// the source position of the `inner` segment at or before it on its line, as bundlers compose
/// a plugin chain's maps; a position `inner` does not cover is left unmapped. `None` when either
/// map is not a valid map.
pub fn compose_maps(outer: &str, inner: &str) -> Option<String> {
    let outer = oxc_sourcemap::SourceMap::from_json_string(outer).ok()?;
    let inner = oxc_sourcemap::SourceMap::from_json_string(inner).ok()?;
    let table = inner.generate_lookup_table();
    let mut builder = oxc_sourcemap::SourceMapBuilder::default();
    let sources: Vec<u32> = (0..inner.get_sources().len() as u32)
        .map(|id| {
            builder.add_source_and_content(
                inner.get_source(id).unwrap_or_default(),
                inner.get_source_content(id).unwrap_or_default(),
            )
        })
        .collect();
    for token in outer.get_tokens() {
        let (line, column) = (token.get_dst_line(), token.get_dst_col());
        let traced = token
            .get_source_id()
            .and_then(|_| inner.lookup_token(&table, token.get_src_line(), token.get_src_col()));
        let Some(traced) = traced.filter(|traced| traced.get_dst_line() == token.get_src_line())
        else {
            continue;
        };
        let name = traced
            .get_name_id()
            .and_then(|id| inner.get_name(id))
            .or_else(|| token.get_name_id().and_then(|id| outer.get_name(id)))
            .map(|name| builder.add_name(name));
        builder.add_token(
            line,
            column,
            traced.get_src_line(),
            traced.get_src_col(),
            traced.get_source_id().map(|id| sources[id as usize]),
            name,
        );
    }
    Some(builder.into_sourcemap().to_json_string())
}
