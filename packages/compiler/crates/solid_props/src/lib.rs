//! The props-object builders both emitters share: property keys, `name: value`, getters, the
//! component ref method and its callable test. They were one copy in each emitter
//! (`docs/simplification.md` step 27); every function is `#[inline]`, so the DOM's hot path keeps
//! them inlined across the crate boundary without LTO.

use oxc_allocator::Vec as ArenaVec;
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_span::Span;
use oxc_str::{Ident, Str};

fn identifier<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Expression<'a> {
    Expression::new_identifier(span, Ident::from_str_in(name, ast), ast)
}

fn member<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    object: Expression<'a>,
    property: &str,
) -> Expression<'a> {
    Expression::new_static_member_expression(
        span,
        object,
        IdentifierName::new(span, Ident::from_str_in(property, ast), ast),
        false,
        ast,
    )
}

/// A ref's target as written, TypeScript wrappers dropped.
#[allow(clippy::wildcard_enum_match_arm)]
#[inline]
pub fn without_ts(mut value: Expression<'_>) -> Expression<'_> {
    loop {
        value = match value {
            Expression::TSAsExpression(inner) => inner.unbox().expression,
            Expression::TSNonNullExpression(inner) => inner.unbox().expression,
            Expression::TSSatisfiesExpression(inner) => inner.unbox().expression,
            other => return other,
        };
    }
}

#[inline]
pub fn statement<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    expression: Expression<'a>,
) -> Statement<'a> {
    Statement::new_expression_statement(span, expression, ast)
}

/// `typeof id === "function" || Array.isArray(id)`.
#[inline]
pub fn callable_test<'a>(ast: &AstBuilder<'a>, span: Span, id: &str) -> Expression<'a> {
    let typeof_ref = Expression::new_binary_expression(
        span,
        Expression::new_unary_expression(
            span,
            UnaryOperator::Typeof,
            identifier(ast, span, id),
            ast,
        ),
        BinaryOperator::StrictEquality,
        Expression::new_string_literal(span, Str::from_str_in("function", ast), None, ast),
        ast,
    );
    let is_array = Expression::new_call_expression(
        span,
        member(ast, span, identifier(ast, span, "Array"), "isArray"),
        None,
        ArenaVec::from_value_in(Argument::from(identifier(ast, span, id)), ast),
        false,
        ast,
    );
    Expression::new_logical_expression(span, typeof_ref, LogicalOperator::Or, is_array, ast)
}

/// `_$applyRef(id, r$)`.
#[inline]
pub fn apply_ref<'a>(ast: &AstBuilder<'a>, span: Span, id: &str) -> Expression<'a> {
    let mut arguments = ArenaVec::with_capacity_in(2, ast);
    arguments.push(Argument::from(identifier(ast, span, id)));
    arguments.push(Argument::from(identifier(ast, span, "r$")));
    Expression::new_call_expression(
        span,
        identifier(ast, span, "_$applyRef"),
        None,
        arguments,
        false,
        ast,
    )
}

#[inline]
fn key<'a>(ast: &AstBuilder<'a>, span: Span, name: &str, identifier: bool) -> PropertyKey<'a> {
    if identifier {
        PropertyKey::new_static_identifier(span, Ident::from_str_in(name, ast), ast)
    } else {
        PropertyKey::new_static_string_literal(span, Str::from_str_in(name, ast), None, ast)
    }
}

/// `name: value`.
#[inline]
pub fn init_property<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    value: Expression<'a>,
) -> ObjectPropertyKind<'a> {
    ObjectPropertyKind::new_object_property(
        span,
        PropertyKind::Init,
        key(ast, span, name, is_identifier_key(name)),
        value,
        false,
        false,
        ast,
    )
}

#[inline]
fn function<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    params: Vec<FormalParameter<'a>>,
    statements: Vec<Statement<'a>>,
) -> Expression<'a> {
    let mut items = ArenaVec::with_capacity_in(params.len(), ast);
    items.extend(params);
    let params =
        FormalParameters::boxed(span, FormalParameterKind::FormalParameter, items, None, ast);
    let mut body = ArenaVec::with_capacity_in(statements.len(), ast);
    body.extend(statements);
    let body = FunctionBody::boxed(span, ArenaVec::new_in(ast), body, ast);
    Expression::new_function_expression(
        span,
        FunctionType::FunctionExpression,
        None,
        false,
        false,
        false,
        None,
        None,
        params,
        None,
        Some(body),
        ast,
    )
}

/// `get name() { ...setup; return value; }`.
#[inline]
pub fn getter<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    mut setup: Vec<Statement<'a>>,
    value: Expression<'a>,
) -> ObjectPropertyKind<'a> {
    setup.push(Statement::new_return_statement(span, Some(value), ast));
    getter_with_statements(ast, span, name, setup)
}

/// `get name() { ...statements }`: a key that is a reserved word is written as a string.
#[inline]
pub fn getter_with_statements<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    statements: Vec<Statement<'a>>,
) -> ObjectPropertyKind<'a> {
    let identifier = is_identifier_key(name) && !RESERVED_WORDS.contains(&name);
    ObjectPropertyKind::new_object_property(
        span,
        PropertyKind::Get,
        key(ast, span, name, identifier),
        function(ast, span, Vec::new(), statements),
        false,
        false,
        ast,
    )
}

/// The names of [`target_temps`]: the object's temp, then the key's when the target is
/// computed.
#[inline]
pub fn target_temp_ids(computed: bool, mut fresh: impl FnMut(&str) -> String) -> Vec<String> {
    let mut ids = vec![fresh("_ro$")];
    if computed {
        ids.push(fresh("_rk$"));
    }
    ids
}

/// A ref target holding JSX (`RefKind::AssignableOnce`), `object[key]` or `object.name`, as
/// `var _ro$ = object;` (and `var _rk$ = key;`, `ids` naming them in that order) and the same
/// member of the temps: the target's object and key are evaluated once, in source order, then
/// the member is read, and assigned on fallback.
#[allow(clippy::wildcard_enum_match_arm)]
#[inline]
pub fn target_temps<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    target: Expression<'a>,
    ids: &[String],
) -> (Vec<Statement<'a>>, Expression<'a>) {
    let var = |name: &str, init: Expression<'a>| {
        let declarator = VariableDeclarator::new(
            span,
            BindingPattern::new_binding_identifier(span, Ident::from_str_in(name, ast), ast),
            None,
            Some(init),
            false,
            ast,
        );
        Statement::VariableDeclaration(VariableDeclaration::boxed(
            span,
            VariableDeclarationKind::Var,
            ArenaVec::from_value_in(declarator, ast),
            false,
            ast,
        ))
    };
    match (target, ids) {
        (Expression::ComputedMemberExpression(member), [object, key]) => {
            let member = member.unbox();
            let read = Expression::new_computed_member_expression(
                span,
                identifier(ast, span, object),
                identifier(ast, span, key),
                false,
                ast,
            );
            (
                vec![var(object, member.object), var(key, member.expression)],
                read,
            )
        }
        (Expression::StaticMemberExpression(member), [object]) => {
            let member = member.unbox();
            let read = Expression::new_static_member_expression(
                span,
                identifier(ast, span, object),
                member.property,
                false,
                ast,
            );
            (vec![var(object, member.object)], read)
        }
        _ => unreachable!("planned only for a member, with a temp for its object and key"),
    }
}

/// `ref(r$) { ...statements }`.
#[inline]
pub fn ref_method<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    statements: Vec<Statement<'a>>,
) -> ObjectPropertyKind<'a> {
    let pattern = BindingPattern::new_binding_identifier(span, Ident::from_str_in("r$", ast), ast);
    let param = FormalParameter::new(
        span,
        ArenaVec::new_in(ast),
        pattern,
        None,
        None,
        false,
        None,
        false,
        false,
        ast,
    );
    ObjectPropertyKind::new_object_property(
        span,
        PropertyKind::Init,
        key(ast, span, "ref", true),
        function(ast, span, vec![param], statements),
        true,
        false,
        ast,
    )
}

/// An ASCII identifier: what legacy writes as a bare property key.
#[inline]
pub fn is_identifier_key(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first == '_' || first == '$' || first.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c == '$' || c.is_ascii_alphanumeric())
}

/// Babel's reserved words, which `t.isValidIdentifier` rejects as getter names.
const RESERVED_WORDS: &[&str] = &[
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "new",
    "null",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "let",
    "static",
    "implements",
    "interface",
    "package",
    "private",
    "protected",
    "public",
    "await",
];
