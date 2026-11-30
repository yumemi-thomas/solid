//! Parsing: turns a document into the tree every later crate reads.
//!
//! This is the only crate that reads source bytes. Questions that need the text around a node,
//! such as "is this expression preceded by a `/*@static*/` comment", are answered here.

pub mod babel;
#[cfg(feature = "tsrx")]
pub mod tsrx;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Comment, JSXAttribute, JSXAttributeValue, JSXExpression, JSXExpressionContainer, Program,
};
use oxc_parser::{ParseOptions, Parser};
use oxc_span::{SourceType, Span};
use oxc_syntax::{identifier::is_white_space, line_terminator::is_line_terminator};
use solid_kernel::{Diagnostic, Document};

/// A parsed module. The tree is never changed while facts are computed from it.
pub struct Module<'a> {
    pub program: Program<'a>,
    pub source_type: SourceType,
    source: &'a str,
    /// Built by the TSRX frontend.
    tsrx: bool,
}

impl<'a> Module<'a> {
    /// A module whose tree another frontend built: its spans index `program.source_text`.
    pub fn from_program(program: Program<'a>) -> Self {
        Self {
            source: program.source_text,
            source_type: program.source_type,
            program,
            tsrx: false,
        }
    }

    pub fn source(&self) -> &'a str {
        self.source
    }

    /// Whether the TSRX frontend built the tree (from `.tsrx` source).
    pub fn is_tsrx(&self) -> bool {
        self.tsrx
    }

    pub fn comments(&self) -> &[Comment] {
        &self.program.comments
    }

    /// Whether any comment's text (delimiters and surrounding whitespace removed) is `marker`:
    /// when none is, nothing is marked.
    pub fn has_marker(&self, marker: &str) -> bool {
        self.comments()
            .iter()
            .any(|comment| comment_text(self.source, comment.span) == marker)
    }

    /// Whether the comments right before `position` start with `marker`: the run of comments
    /// separated only by whitespace and `(`, ending at `position`, whose first comment's text
    /// (delimiters and surrounding whitespace removed) equals `marker`.
    pub fn is_marked(&self, position: u32, marker: &str) -> bool {
        let comments = self.comments();
        let mut index = comments.partition_point(|comment| comment.span.end <= position);
        let mut boundary = position;
        let mut first = None;
        while index > 0 {
            let comment = &comments[index - 1];
            if !self.gap_is_trivia(comment.span.end, boundary) {
                break;
            }
            first = Some(comment.span);
            boundary = comment.span.start;
            index -= 1;
        }
        first.is_some_and(|span| comment_text(self.source, span) == marker)
    }

    /// Whether the first thing after `start`, whitespace aside, is a comment that ends before
    /// `end` and reads `marker` (a static marker opening `{/*@static*/ ...value}`).
    pub fn opens_with_marker(&self, start: u32, end: u32, marker: &str) -> bool {
        let comments = self.comments();
        let index = comments.partition_point(|comment| comment.span.start < start);
        comments.get(index).is_some_and(|comment| {
            comment.span.end <= end
                && self.source[start as usize..comment.span.start as usize]
                    .chars()
                    .all(is_js_whitespace)
                && comment_text(self.source, comment.span) == marker
        })
    }

    /// Whether a comment declares `@jsxImportSource <source>`: exactly one occurrence of the
    /// pragma in the comment, followed by `source` and nothing else but whitespace.
    pub fn has_jsx_import_source(&self, source: &str) -> bool {
        self.comments().iter().any(|comment| {
            let text = comment.content_span().source_text(self.source);
            let mut pieces = text.split("@jsxImportSource");
            pieces.next();
            matches!((pieces.next(), pieces.next()), (Some(rest), None) if rest.trim() == source)
        })
    }

    fn gap_is_trivia(&self, start: u32, end: u32) -> bool {
        self.source[start as usize..end as usize]
            .chars()
            .all(|c| c == '(' || is_js_whitespace(c))
    }
}

/// The text of a comment without its delimiters and without surrounding whitespace.
fn comment_text(source: &str, span: Span) -> &str {
    let raw = &source[span.start as usize..span.end as usize];
    let body = raw
        .strip_prefix("/*")
        .and_then(|rest| rest.strip_suffix("*/"))
        .or_else(|| raw.strip_prefix("//"))
        .unwrap_or(raw);
    body.trim_matches(is_js_whitespace)
}

fn is_js_whitespace(c: char) -> bool {
    is_white_space(c) || is_line_terminator(c)
}

/// The dialect a file name selects; TSX when there is none.
pub fn source_type(path: &str) -> Result<SourceType, Diagnostic> {
    if path.is_empty() {
        return Ok(SourceType::tsx());
    }
    SourceType::from_path(path).map_err(|error| {
        Diagnostic::error("solid/configuration", Span::default(), error.to_string())
    })
}

/// The dialect for the passes that run before or beside the JSX transform: an unknown extension
/// (`.tsrx` included) reads as TSX instead of failing.
pub fn lenient_source_type(path: &str) -> SourceType {
    SourceType::from_path(path).unwrap_or_else(|_| SourceType::tsx())
}

/// Rewrites every JSX element or fragment written bare as an attribute value (`a=<b />`) as
/// the expression container it means (`a={<b />}`), for the JSX transform. A byte scan for
/// `=` then `<` skips the walk in modules without one.
pub fn normalize_jsx_attribute_values<'a>(allocator: &'a Allocator, program: &mut Program<'a>) {
    let source = program.source_text.as_bytes();
    let mut candidate = false;
    for (index, byte) in source.iter().enumerate() {
        if *byte == b'=' {
            let next = source[index + 1..]
                .iter()
                .find(|byte| !byte.is_ascii_whitespace());
            if next == Some(&b'<') {
                candidate = true;
                break;
            }
        }
    }
    if !candidate {
        return;
    }
    struct Normalize<'a> {
        ast: oxc_ast::builder::AstBuilder<'a>,
    }
    impl<'a> oxc_ast_visit::VisitMut<'a> for Normalize<'a> {
        fn visit_jsx_attribute(&mut self, attribute: &mut JSXAttribute<'a>) {
            if let Some(value) = &mut attribute.value
                && matches!(
                    value,
                    JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)
                )
            {
                let span = oxc_span::GetSpan::span(&*value);
                let placeholder =
                    JSXAttributeValue::ExpressionContainer(JSXExpressionContainer::boxed(
                        span,
                        JSXExpression::new_empty_expression(span, &self.ast),
                        &self.ast,
                    ));
                let expression = match std::mem::replace(value, placeholder) {
                    JSXAttributeValue::Element(element) => JSXExpression::JSXElement(element),
                    JSXAttributeValue::Fragment(fragment) => JSXExpression::JSXFragment(fragment),
                    _ => unreachable!(),
                };
                *value = JSXAttributeValue::ExpressionContainer(JSXExpressionContainer::boxed(
                    span, expression, &self.ast,
                ));
            }
            oxc_ast_visit::walk_mut::walk_jsx_attribute(self, attribute);
        }
    }
    let mut normalize = Normalize {
        ast: oxc_ast::builder::AstBuilder::new(allocator),
    };
    oxc_ast_visit::VisitMut::visit_program(&mut normalize, program);
}

/// Parses a TSX/JSX/JS/TS document. Parentheses are not kept as nodes.
pub fn parse<'a>(
    allocator: &'a Allocator,
    document: &Document<'a>,
) -> Result<Module<'a>, Diagnostic> {
    parse_as(allocator, document, source_type(document.path)?)
}

/// Parses with an explicit dialect.
pub fn parse_as<'a>(
    allocator: &'a Allocator,
    document: &Document<'a>,
    source_type: SourceType,
) -> Result<Module<'a>, Diagnostic> {
    let parsed = Parser::new(allocator, document.source, source_type)
        .with_options(ParseOptions {
            preserve_parens: false,
            ..ParseOptions::default()
        })
        .parse();
    // Oxc reports TS 18007 for parenthesized sequences in JSX containers, which the compiler
    // accepts; every other diagnostic is a real error.
    if let Some(error) = parsed
        .diagnostics
        .iter()
        .map(ToString::to_string)
        .find(|message| !message.contains("JSX expressions may not use the comma operator"))
    {
        return Err(Diagnostic::error("solid/parse", Span::default(), error));
    }
    Ok(Module {
        program: parsed.program,
        source_type,
        source: document.source,
        tsrx: false,
    })
}
