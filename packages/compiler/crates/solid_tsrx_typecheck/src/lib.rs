//! TSRX's typecheck projection: the back end that turns a frontend's projected TSX into the
//! virtual TSX type-checking tools read, with its maps back to the authored TSRX.
//!
//! A frontend projects authored TSRX to TSX text and records, in a [`ProjectionMap`], every
//! authored range it copied. [`typecheck_tsx`] parses that text, renames the Solid helpers the
//! projection generated to fresh `__tsrx_*` names and imports them, prints it once, and returns
//! the code, a source map composed back to the authored TSRX, the exact equal-text mappings and
//! the embedded regions. It does not run Solid's DOM, SSR or universal transforms.
//! [`utf16::to_utf16`] converts the offsets for a host whose strings are UTF-16.

mod names;
mod project;
mod source_map;
pub mod utf16;

use std::{collections::HashMap, path::PathBuf};

use oxc_allocator::{Allocator, Vec as ArenaVec};
use oxc_ast::ast::{
    BindingIdentifier, IdentifierReference, ImportDeclaration, ImportDeclarationSpecifier,
    ImportOrExportKind, JSXIdentifier, ModuleExportName, Program, Statement, StringLiteral,
};
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::VisitMut;
use oxc_codegen::{Codegen, CodegenOptions};
use oxc_semantic::SemanticBuilder;
use oxc_span::Span;
use oxc_str::{Ident, Str};
use solid_kernel::{Diagnostic, Document};

use names::Names;
use solid_tsrx::{FrontendError, semantic::EmbeddedKind};
pub use source_map::ProjectionMap;

const TYPECHECK_HELPERS: [(&str, &str, &str); 7] = [
    ("For", "solid-js", "__tsrx_For"),
    ("Show", "solid-js", "__tsrx_Show"),
    ("Switch", "solid-js", "__tsrx_Switch"),
    ("Match", "solid-js", "__tsrx_Match"),
    ("Errored", "solid-js", "__tsrx_Errored"),
    ("Loading", "solid-js", "__tsrx_Loading"),
    ("Dynamic", "@solidjs/web", "__tsrx_Dynamic"),
];

/// Options for the unstable host-independent typecheck projection.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TsrxTypecheckProjectionOptions {
    pub filename: Option<String>,
}

/// Language of an authored embedded region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TsrxEmbeddedRegionKind {
    Css,
    Script,
}

/// Authored embedded-language region.
///
/// Rust offsets are UTF-8 byte offsets. Host adapters must convert them to
/// their string-coordinate domain (the Node adapter exposes UTF-16 units).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TsrxEmbeddedRegion {
    pub kind: TsrxEmbeddedRegionKind,
    pub start: u32,
    pub end: u32,
    pub content: String,
}

/// Exact equal-text range between authored TSRX and generated virtual TSX.
///
/// Rust offsets and lengths are UTF-8 bytes. Host adapters must convert both
/// coordinate spaces to their native string-offset domain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TsrxTypecheckMapping {
    pub source_start: u32,
    pub generated_start: u32,
    pub length: u32,
}

/// Owned projected virtual TSX and its authored sidecars.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TsrxTypecheckProjection {
    pub code: String,
    pub source_map: String,
    pub mappings: Vec<TsrxTypecheckMapping>,
    pub css: String,
    pub css_hash: Option<String>,
    pub embedded_regions: Vec<TsrxEmbeddedRegion>,
}

/// An authored embedded region as the frontend found it: its language and its byte range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EmbeddedSpan {
    pub kind: TsrxEmbeddedRegionKind,
    pub start: u32,
    pub end: u32,
}

/// What a frontend projected from one authored TSRX module.
pub struct ProjectedTsx<'p> {
    /// The projected TSX.
    pub text: &'p str,
    /// The authored ranges copied into `text`.
    pub map: &'p ProjectionMap,
    /// The scoped stylesheets, joined.
    pub css: String,
    /// The scope hashes, joined with spaces, or `None` without a style.
    pub css_hash: Option<String>,
    /// The embedded CSS and raw-text script bodies, in authored order.
    pub embedded: &'p [EmbeddedSpan],
}

/// Projects authored TSRX into valid TSX for typechecking tools: the engine (recovering from
/// what tooling tolerates), the semantic IR and the style plan of `solid_tsrx`, the projection to
/// TSX ([`project`]), then [`typecheck_tsx`]. Moved from legacy, which calls it; errors are
/// legacy's (a frontend or projection error is a parse error with its `(line:column)`).
pub fn project_tsrx_for_typecheck(
    source: &str,
    options: &TsrxTypecheckProjectionOptions,
) -> Result<TsrxTypecheckProjection, FrontendError> {
    let filename = options.filename.as_deref().unwrap_or("input.tsrx");
    let (tape, recovered) = solid_tsrx::parse_tooling_tape(source, filename)?;
    let semantic = if recovered {
        solid_tsrx::lower_recovered_semantic(source, &tape)?
    } else {
        solid_tsrx::lower_semantic(source, &tape)?
    };
    let project::Projection {
        text,
        css,
        css_hash,
        embedded_regions,
        source_map,
    } = project::project(source, filename, &semantic, true).map_err(|error| {
        let (line, column) = solid_tsrx::line_column(source, error.start);
        FrontendError::new(format!("{} ({line}:{column})", error.message))
    })?;
    let embedded = embedded_regions
        .iter()
        .map(|region| EmbeddedSpan {
            kind: match region.kind {
                EmbeddedKind::Css => TsrxEmbeddedRegionKind::Css,
                EmbeddedKind::Script => TsrxEmbeddedRegionKind::Script,
            },
            start: region.span.start,
            end: region.span.end,
        })
        .collect::<Vec<_>>();
    let projected = ProjectedTsx {
        text: &text,
        map: &source_map,
        css,
        css_hash,
        embedded: &embedded,
    };
    typecheck_tsx(source, filename, projected).map_err(|diagnostic| match diagnostic.code {
        "solid/parse" => FrontendError::new(diagnostic.message),
        _ => FrontendError::transform(diagnostic.message),
    })
}

/// Turns a projection of `source` (named `filename` in the source map) into typecheckable TSX.
///
/// Errors carry the code `solid/parse` when the projected TSX or an embedded region is invalid,
/// and `solid/typecheck` when printing produced no source map.
pub fn typecheck_tsx(
    source: &str,
    filename: &str,
    projected: ProjectedTsx<'_>,
) -> Result<TsrxTypecheckProjection, Diagnostic> {
    let allocator = Allocator::default();
    let document = Document::new(projected.text, filename);
    let mut program =
        solid_syntax::parse_as(&allocator, &document, oxc_span::SourceType::tsx())?.program;
    inject_typecheck_helpers(&allocator, &mut program, projected.map);
    let build = Codegen::new()
        .with_options(CodegenOptions {
            source_map_path: Some(PathBuf::from(filename)),
            ..CodegenOptions::default()
        })
        .build(&program);
    let intermediate = build.map.as_ref().ok_or_else(|| {
        Diagnostic::error(
            "solid/typecheck",
            Span::default(),
            "TSRX typecheck projection did not produce a source map",
        )
    })?;
    let mappings = source_map::exact_mappings(
        intermediate,
        projected.map,
        projected.text,
        source,
        &build.code,
    )
    .into_iter()
    .map(|mapping| TsrxTypecheckMapping {
        source_start: mapping.authored_start,
        generated_start: mapping.generated_start,
        length: mapping.length,
    })
    .collect();
    let source_map = source_map::compose(
        intermediate,
        projected.map,
        projected.text,
        source,
        filename,
    );

    Ok(TsrxTypecheckProjection {
        code: build.code,
        source_map,
        mappings,
        css: projected.css,
        css_hash: projected.css_hash,
        embedded_regions: collect_embedded_regions(source, projected.embedded)?,
    })
}

fn inject_typecheck_helpers<'a>(
    allocator: &'a Allocator,
    program: &mut Program<'a>,
    projection: &ProjectionMap,
) {
    let semantic = SemanticBuilder::new()
        .with_build_nodes(true)
        .build(program)
        .semantic;
    let mut names = Names::from_semantic(&semantic);
    drop(semantic);
    let aliases = TYPECHECK_HELPERS
        .iter()
        .map(|(name, _, prefix)| (*name, names.allocate(prefix)))
        .collect::<HashMap<_, _>>();
    let mut renamer = TypecheckHelperRenamer {
        ast: AstBuilder::new(allocator),
        projection,
        aliases: &aliases,
        used: HashMap::new(),
    };
    renamer.visit_program(program);

    for source in ["@solidjs/web", "solid-js"] {
        let helpers = TYPECHECK_HELPERS
            .iter()
            .filter_map(|(name, helper_source, _)| {
                (*helper_source == source)
                    .then(|| {
                        renamer
                            .used
                            .get(name)
                            .map(|span| (*name, aliases[*name].as_str(), *span))
                    })
                    .flatten()
            })
            .collect::<Vec<_>>();
        if !helpers.is_empty() {
            program
                .body
                .insert(0, helper_import(allocator, source, &helpers));
        }
    }
}

struct TypecheckHelperRenamer<'a, 'p> {
    ast: AstBuilder<'a>,
    projection: &'p ProjectionMap,
    aliases: &'p HashMap<&'static str, String>,
    used: HashMap<&'static str, Span>,
}

impl<'a> TypecheckHelperRenamer<'a, '_> {
    fn renamed_helper(&mut self, identifier: &str, span: Span) -> Option<String> {
        let (name, alias) = self.aliases.iter().find(|(name, _)| identifier == **name)?;
        if self.projection.authored_offset(span.start).is_some() {
            return None;
        }
        self.used.entry(*name).or_insert(span);
        Some(alias.clone())
    }
}

impl<'a> VisitMut<'a> for TypecheckHelperRenamer<'a, '_> {
    fn visit_jsx_identifier(&mut self, identifier: &mut JSXIdentifier<'a>) {
        if let Some(name) = self.renamed_helper(identifier.name.as_str(), identifier.span) {
            identifier.name = Str::from_str_in(&name, &self.ast);
        }
    }

    fn visit_identifier_reference(&mut self, identifier: &mut IdentifierReference<'a>) {
        if let Some(name) = self.renamed_helper(identifier.name.as_str(), identifier.span) {
            identifier.name = Str::from_str_in(&name, &self.ast).into();
        }
    }
}

fn helper_import<'a>(
    allocator: &'a Allocator,
    source: &str,
    helpers: &[(&str, &str, Span)],
) -> Statement<'a> {
    let ast = AstBuilder::new(allocator);
    let span = helpers[0].2;
    let mut specifiers = ArenaVec::with_capacity_in(helpers.len(), &ast);
    for (imported, local, _) in helpers {
        specifiers.push(ImportDeclarationSpecifier::new_import_specifier(
            span,
            ModuleExportName::new_identifier_name(span, Ident::from_str_in(imported, &ast), &ast),
            BindingIdentifier::new(span, Ident::from_str_in(local, &ast), &ast),
            ImportOrExportKind::Value,
            &ast,
        ));
    }
    Statement::ImportDeclaration(ImportDeclaration::boxed(
        span,
        Some(specifiers),
        StringLiteral::new(span, Str::from_str_in(source, &ast), None, &ast),
        None,
        None,
        ImportOrExportKind::Value,
        &ast,
    ))
}

fn collect_embedded_regions(
    source: &str,
    regions: &[EmbeddedSpan],
) -> Result<Vec<TsrxEmbeddedRegion>, Diagnostic> {
    regions
        .iter()
        .map(|region| {
            let content = source
                .get(region.start as usize..region.end as usize)
                .ok_or_else(|| {
                    Diagnostic::error(
                        "solid/parse",
                        Span::default(),
                        "TSRX parser returned an invalid embedded region span",
                    )
                })?
                .to_owned();
            Ok(TsrxEmbeddedRegion {
                kind: region.kind,
                start: region.start,
                end: region.end,
                content,
            })
        })
        .collect()
}
