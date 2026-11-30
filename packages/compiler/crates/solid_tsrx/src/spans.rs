//! Span hygiene for the directly lowered TSRX program.
//!
//! The lowering builds Solid JSX nodes in place of TSRX constructs. Nodes it
//! synthesizes carry empty (`start == end`) spans, cleared to `(0, 0)` so the
//! source map only anchors authored text. Authored spans are kept with or
//! without a source map.

use oxc_ast::ast::Program;
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::Span;

pub fn clear_generated_spans(program: &mut Program<'_>) {
    GeneratedSpanClearer.visit_program(program);
}

struct GeneratedSpanClearer;

impl<'a> VisitMut<'a> for GeneratedSpanClearer {
    fn visit_span(&mut self, span: &mut Span) {
        if span.start == span.end {
            *span = Span::default();
        }
        walk_mut::walk_span(self, span);
    }
}
