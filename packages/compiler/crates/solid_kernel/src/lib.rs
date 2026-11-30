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
///
/// First it parenthesizes the operands oxc's printer writes bare although they would not read
/// back ([`Parenthesize`]).
pub fn print<'a>(
    allocator: &'a oxc_allocator::Allocator,
    program: &mut oxc_ast::ast::Program<'a>,
    source_map_path: Option<&str>,
) -> Printed {
    oxc_ast_visit::VisitMut::visit_program(
        &mut Parenthesize {
            ast: oxc_ast::builder::AstBuilder::new(allocator),
        },
        program,
    );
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

/// Oxc's printer drops parentheses and decides them by precedence alone, which writes three
/// operands so they read back as something else:
///
/// - JSX as an operand of a comparison or of TypeScript's `!`: `<a /> < b` and `<a />!` do not
///   parse;
/// - `a < b` as the left operand of `>` or `>=`: `a < b > c` reads as type arguments in
///   TypeScript (other chains, `a < b <= c`, read back as they are);
/// - a TypeScript `as` or `satisfies` before `<`: `e as T < b` reads as type arguments.
///
/// Each such operand is put in a sequence of one expression, which the printer always
/// parenthesizes there: `(<a />) < b`, `(a < b) > c`, `(e as T) < b`.
struct Parenthesize<'a> {
    ast: oxc_ast::builder::AstBuilder<'a>,
}

impl<'a> Parenthesize<'a> {
    fn wrap(&self, expression: &mut oxc_ast::ast::Expression<'a>) {
        use oxc_allocator::TakeIn;
        let span = oxc_span::GetSpan::span(&*expression);
        let inner = expression.take_in(&self.ast);
        *expression = oxc_ast::ast::Expression::new_sequence_expression(
            span,
            oxc_allocator::Vec::from_value_in(inner, &self.ast),
            &self.ast,
        );
    }
}

fn is_jsx(expression: &oxc_ast::ast::Expression<'_>) -> bool {
    matches!(
        expression,
        oxc_ast::ast::Expression::JSXElement(_) | oxc_ast::ast::Expression::JSXFragment(_)
    )
}

impl<'a> oxc_ast_visit::VisitMut<'a> for Parenthesize<'a> {
    fn visit_binary_expression(&mut self, binary: &mut oxc_ast::ast::BinaryExpression<'a>) {
        use oxc_ast::ast::Expression;
        use oxc_syntax::operator::BinaryOperator;
        oxc_ast_visit::walk_mut::walk_binary_expression(self, binary);
        if !binary.operator.is_compare() {
            return;
        }
        let left = match &binary.left {
            Expression::BinaryExpression(inner) => {
                inner.operator == BinaryOperator::LessThan
                    && matches!(
                        binary.operator,
                        BinaryOperator::GreaterThan | BinaryOperator::GreaterEqualThan
                    )
            }
            Expression::TSAsExpression(_) | Expression::TSSatisfiesExpression(_) => {
                binary.operator == BinaryOperator::LessThan
            }
            left => is_jsx(left),
        };
        if left {
            self.wrap(&mut binary.left);
        }
        if is_jsx(&binary.right) {
            self.wrap(&mut binary.right);
        }
    }

    fn visit_ts_non_null_expression(
        &mut self,
        non_null: &mut oxc_ast::ast::TSNonNullExpression<'a>,
    ) {
        oxc_ast_visit::walk_mut::walk_ts_non_null_expression(self, non_null);
        if is_jsx(&non_null.expression) {
            self.wrap(&mut non_null.expression);
        }
    }
}
