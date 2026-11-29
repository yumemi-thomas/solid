//! Builds the nodes of a laid-out module: each root's value and the temps it assigns, and the
//! prelude legacy prepends (`prepend_helpers`).
//!
//! Every generated node carries the span legacy gives it, which places comments and source-map
//! segments.

use oxc_allocator::Vec as ArenaVec;
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_span::{SPAN, Span};
use oxc_str::{Ident, Str};
use solid_kernel::Imports;

use crate::{Layout, NodeLayout, RootLayout};

/// A root's value, and the temps it assigns first (`name = init`), in order: declared before
/// its statement in a statement position, else assigned in a sequence before the value and
/// declared bare in the scope around it.
pub struct Built<'a> {
    pub value: Expression<'a>,
    pub temps: Vec<(&'a str, Expression<'a>)>,
    /// The root's span, which the declarations and assignments carry.
    pub span: Span,
}

/// Builds a laid-out root.
pub fn build_node<'a>(ast: &AstBuilder<'a>, node: &NodeLayout) -> Built<'a> {
    match node {
        NodeLayout::Template(layout) => build_template(ast, layout),
    }
}

/// `_$ssr(_tmpl$N)`.
fn build_template<'a>(ast: &AstBuilder<'a>, layout: &RootLayout) -> Built<'a> {
    let span = layout.span;
    let arguments =
        ArenaVec::from_value_in(Argument::from(identifier(ast, span, &layout.template)), ast);
    let value = Expression::new_call_expression(
        span,
        identifier(ast, span, "_$ssr"),
        None,
        arguments,
        false,
        ast,
    );
    Built {
        value,
        temps: Vec::new(),
        span,
    }
}

pub(crate) fn identifier<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Expression<'a> {
    Expression::new_identifier(span, Ident::from_str_in(name, ast), ast)
}

pub(crate) fn string<'a>(ast: &AstBuilder<'a>, span: Span, value: &str) -> Expression<'a> {
    Expression::new_string_literal(span, Str::from_str_in(value, ast), None, ast)
}

fn declarator<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    init: Option<Expression<'a>>,
) -> VariableDeclarator<'a> {
    VariableDeclarator::new(
        span,
        BindingPattern::new_binding_identifier(span, Ident::from_str_in(name, ast), ast),
        None,
        init,
        false,
        ast,
    )
}

/// `var a = init, b = init;` (or `var a, b;` without initializers), spanned `span`.
pub fn var_declaration<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    declarators: impl IntoIterator<Item = (&'a str, Option<Expression<'a>>)>,
) -> Statement<'a> {
    let declarators = ArenaVec::from_iter_in(
        declarators
            .into_iter()
            .map(|(name, init)| declarator(ast, span, name, init)),
        ast,
    );
    Statement::VariableDeclaration(VariableDeclaration::boxed(
        span,
        VariableDeclarationKind::Var,
        declarators,
        false,
        ast,
    ))
}

/// `var a, b;`: the temps a scope declares bare, in the order they were pushed (Babel's
/// `Scope.push`, one declaration per scope); `None` without any.
pub fn bare_vars<'a>(ast: &AstBuilder<'a>, names: &[&str]) -> Option<Statement<'a>> {
    if names.is_empty() {
        return None;
    }
    let names: Vec<&'a str> = names
        .iter()
        .map(|name| Ident::from_str_in(name, ast).as_str())
        .collect();
    Some(var_declaration(
        ast,
        SPAN,
        names.into_iter().map(|name| (name, None)),
    ))
}

/// The helper imports, the program's bare temps, then the template declarations: legacy's
/// prelude (`prepend_helpers`).
pub fn build_prelude<'a>(
    ast: &AstBuilder<'a>,
    imports: &Imports,
    layout: &Layout,
    program_vars: &[&str],
) -> Vec<Statement<'a>> {
    let span = SPAN;
    let mut statements = Vec::with_capacity(layout.templates.len() + 4);
    for import in imports.sorted() {
        let specifier = ImportDeclarationSpecifier::new_import_specifier(
            span,
            ModuleExportName::new_identifier_name(
                span,
                Ident::from_str_in(&import.imported, ast),
                ast,
            ),
            BindingIdentifier::new(span, Ident::from_str_in(&import.local, ast), ast),
            ImportOrExportKind::Value,
            ast,
        );
        statements.push(Statement::ImportDeclaration(ImportDeclaration::boxed(
            span,
            Some(ArenaVec::from_value_in(specifier, ast)),
            StringLiteral::new(span, Str::from_str_in(&import.module, ast), None, ast),
            None,
            None,
            ImportOrExportKind::Value,
            ast,
        )));
    }
    statements.extend(bare_vars(ast, program_vars));
    for template in &layout.templates {
        // One part is a string, several an array of strings.
        let init = match template.parts.as_slice() {
            [part] => string(ast, span, part),
            parts => Expression::new_array_expression(
                span,
                ArenaVec::from_iter_in(
                    parts
                        .iter()
                        .map(|part| ArrayExpressionElement::from(string(ast, span, part))),
                    ast,
                ),
                ast,
            ),
        };
        let name = Ident::from_str_in(&template.name, ast).as_str();
        statements.push(var_declaration(ast, span, [(name, Some(init))]));
    }
    statements
}
