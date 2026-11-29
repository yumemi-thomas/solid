//! Builds the nodes of a laid-out root.
//!
//! Hole expressions move out of the root's JSX (the root is replaced, so nothing else reads
//! them); every generated node carries the span legacy gives it, which places comments and
//! source-map segments.

use oxc_allocator::{Box as ArenaBox, CloneIn, GetAllocator, TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::{SPAN, Span};
use oxc_str::{Ident, Str};
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
use solid_kernel::Imports;
use solid_plan::{Condition, Root};

use crate::{Declaration, InsertCall, Layout, Marker, Operation, RootLayout, Shape};

/// A root's hole expressions, moved out of its JSX, by node.
pub type Sources<'a> = FxHashMap<NodeId, Expression<'a>>;

/// Moves every expression of a root's containers and spread children out of its JSX.
pub fn take_sources<'a>(element: &mut JSXElement<'a>, ast: &AstBuilder<'a>) -> Sources<'a> {
    struct Take<'a, 'b> {
        ast: &'b AstBuilder<'a>,
        sources: Sources<'a>,
    }
    impl<'a> VisitMut<'a> for Take<'a, '_> {
        fn visit_jsx_expression_container(&mut self, container: &mut JSXExpressionContainer<'a>) {
            if let Some(expression) = container.expression.as_expression() {
                let node = expression.node_id();
                let expression = container.expression.take_in(self.ast).into_expression();
                self.sources.insert(node, expression);
            }
        }
        fn visit_jsx_spread_child(&mut self, spread: &mut JSXSpreadChild<'a>) {
            let node = spread.expression.node_id();
            self.sources
                .insert(node, spread.expression.take_in(self.ast));
        }
    }
    let mut take = Take {
        ast,
        sources: FxHashMap::default(),
    };
    walk_mut::walk_jsx_element(&mut take, element);
    take.sources
}

fn identifier<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Expression<'a> {
    Expression::new_identifier(span, Ident::from_str_in(name, ast), ast)
}

fn call<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: Expression<'a>,
    arguments: ArenaVec<'a, Argument<'a>>,
) -> Expression<'a> {
    Expression::new_call_expression(span, callee, None, arguments, false, ast)
}

fn member<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    object: Expression<'a>,
    name: &str,
) -> Expression<'a> {
    Expression::new_static_member_expression(
        span,
        object,
        IdentifierName::new(span, Ident::from_str_in(name, ast), ast),
        false,
        ast,
    )
}

fn var_statement<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    init: Expression<'a>,
) -> Statement<'a> {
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
}

/// A root's value and the setup statements that must run first: `_tmpl$()` alone, or
/// `var _el$ = _tmpl$();`, its walks and its operations, with `_el$` as the value.
pub fn build_root<'a>(
    ast: &AstBuilder<'a>,
    root: &Root,
    layout: &RootLayout,
    memo: Option<&str>,
    sources: &mut Sources<'a>,
) -> (Expression<'a>, Vec<Statement<'a>>) {
    let span = root.span;
    let template = call(
        ast,
        span,
        identifier(ast, span, &layout.template),
        ArenaVec::new_in(ast),
    );
    if !layout.has_setup() {
        return (template, Vec::new());
    }
    let element = &layout.element;
    let mut setup = Vec::with_capacity(1 + layout.declarations.len() + layout.operations.len());
    setup.push(var_statement(ast, span, element, template));
    for declaration in &layout.declarations {
        setup.push(walk_statement(ast, declaration));
    }
    for operation in &layout.operations {
        setup.push(match operation {
            Operation::ClaimElement { element } => {
                let argument = Argument::from(identifier(ast, SPAN, element));
                let claim = call(
                    ast,
                    SPAN,
                    identifier(ast, SPAN, "_$claimElement"),
                    ArenaVec::from_value_in(argument, ast),
                );
                Statement::new_expression_statement(SPAN, claim, ast)
            }
            Operation::OwnerContext { element, span } => {
                let span = *span;
                let target =
                    AssignmentTarget::StaticMemberExpression(StaticMemberExpression::boxed(
                        span,
                        identifier(ast, span, element),
                        IdentifierName::new(span, Ident::from_str_in("_$owner", ast), ast),
                        false,
                        ast,
                    ));
                let owner = call(
                    ast,
                    span,
                    identifier(ast, span, "_$getOwner"),
                    ArenaVec::new_in(ast),
                );
                let assignment = Expression::new_assignment_expression(
                    span,
                    AssignmentOperator::Assign,
                    target,
                    owner,
                    ast,
                );
                Statement::new_expression_statement(span, assignment, ast)
            }
            Operation::Insert(insert) => insert_statement(ast, insert, memo, sources),
        });
    }
    (identifier(ast, span, element), setup)
}

fn walk_statement<'a>(ast: &AstBuilder<'a>, declaration: &Declaration) -> Statement<'a> {
    let walk = &declaration.lookup;
    let mut lookup = identifier(ast, walk.span, &walk.base);
    if walk.first_child {
        lookup = member(ast, walk.span, lookup, "firstChild");
    }
    for _ in 0..walk.siblings {
        lookup = member(ast, walk.span, lookup, "nextSibling");
    }
    var_statement(ast, declaration.span, &declaration.name, lookup)
}

fn insert_statement<'a>(
    ast: &AstBuilder<'a>,
    insert: &InsertCall,
    memo: Option<&str>,
    sources: &mut Sources<'a>,
) -> Statement<'a> {
    let span = insert.span;
    let value = sources
        .remove(&insert.value.0)
        .expect("every hole's expression was taken from the root");
    let value = hole_value(ast, insert, value, memo);
    let mut arguments = ArenaVec::with_capacity_in(5, ast);
    arguments.push(Argument::from(identifier(ast, span, &insert.parent)));
    arguments.push(Argument::from(value));
    match &insert.marker {
        Some(Marker::Node(name)) => arguments.push(Argument::from(identifier(ast, span, name))),
        Some(Marker::Null) => {
            arguments.push(Argument::from(Expression::new_null_literal(span, ast)));
        }
        None => {}
    }
    if let Some(label) = &insert.label {
        while arguments.len() < 4 {
            arguments.push(Argument::from(identifier(ast, span, "undefined")));
        }
        let mut properties = ArenaVec::with_capacity_in(2, ast);
        properties.push(string_property(ast, span, "name", &label.name));
        if let Some(loc) = &label.loc {
            properties.push(string_property(ast, span, "loc", loc));
        }
        arguments.push(Argument::from(Expression::new_object_expression(
            span, properties, ast,
        )));
    }
    let call = call(ast, span, identifier(ast, span, "_$insert"), arguments);
    Statement::new_expression_statement(span, call, ast)
}

fn string_property<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    key: &str,
    value: &str,
) -> ObjectPropertyKind<'a> {
    ObjectPropertyKind::new_object_property(
        span,
        PropertyKind::Init,
        PropertyKey::new_static_identifier(span, Ident::from_str_in(key, ast), ast),
        Expression::new_string_literal(span, Str::from_str_in(value, ast), None, ast),
        false,
        false,
        ast,
    )
}

/// What `insert` receives for a hole.
fn hole_value<'a>(
    ast: &AstBuilder<'a>,
    insert: &InsertCall,
    value: Expression<'a>,
    memo: Option<&str>,
) -> Expression<'a> {
    let span = insert.value_span;
    match &insert.shape {
        Shape::Raw => value,
        Shape::Thunk => thunk(ast, span, value),
        Shape::Callee => {
            let Expression::CallExpression(call) = value else {
                unreachable!("a callee hole is a call");
            };
            call.unbox().callee
        }
        Shape::Condition {
            condition,
            memoized,
        } => {
            let mut hoisted = None;
            let value = condition_value(
                ast,
                span,
                value,
                condition,
                memoized.as_deref(),
                memo,
                &mut hoisted,
            );
            match hoisted {
                Some((name, test)) => {
                    let init = memo_thunk(ast, span, test, memo);
                    let statement = var_statement(ast, span, name, init);
                    iife(ast, span, vec![statement], thunk(ast, span, value))
                }
                None => thunk(ast, span, value),
            }
        }
    }
}

/// Babel's `transformCondition` on a hole's value. `hoist` names the memo of an outermost test;
/// nested tests are memoized inline.
fn condition_value<'a, 'n>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    condition: &Condition,
    hoist: Option<&'n str>,
    memo: Option<&str>,
    hoisted: &mut Option<(&'n str, Expression<'a>)>,
) -> Expression<'a> {
    match (condition, value) {
        (
            Condition::Ternary {
                booleanize,
                consequent,
                alternate,
            },
            Expression::ConditionalExpression(conditional),
        ) => {
            let conditional = conditional.unbox();
            let test = if *booleanize {
                not_not(ast, span, conditional.test)
            } else {
                conditional.test
            };
            let test = test_call(ast, span, test, hoist, memo, hoisted);
            let consequent = branch(ast, span, conditional.consequent, consequent, memo);
            let alternate = branch(ast, span, conditional.alternate, alternate, memo);
            Expression::new_conditional_expression(span, test, consequent, alternate, ast)
        }
        (Condition::Chain(inner), Expression::LogicalExpression(logical)) => {
            let logical = logical.unbox();
            let left = condition_value(ast, span, logical.left, inner, hoist, memo, hoisted);
            Expression::new_logical_expression(span, left, logical.operator, logical.right, ast)
        }
        (Condition::And { bool_left }, Expression::LogicalExpression(logical)) => {
            let logical = logical.unbox();
            if *bool_left {
                let test = test_call(ast, span, logical.left, hoist, memo, hoisted);
                Expression::new_logical_expression(
                    span,
                    test,
                    LogicalOperator::And,
                    logical.right,
                    ast,
                )
            } else {
                let left = logical.left.clone_in(ast.allocator());
                let test = test_call(
                    ast,
                    span,
                    not_not(ast, span, logical.left),
                    hoist,
                    memo,
                    hoisted,
                );
                Expression::new_conditional_expression(span, test, logical.right, left, ast)
            }
        }
        (Condition::Unchanged, value) => value,
        (condition, value) => {
            unreachable!("condition {condition:?} planned for another shape: {value:?}")
        }
    }
}

/// A branch that is itself a condition is transformed inline.
fn branch<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    condition: &Option<Box<Condition>>,
    memo: Option<&str>,
) -> Expression<'a> {
    match condition {
        Some(condition) => condition_value(ast, span, value, condition, None, memo, &mut None),
        None => value,
    }
}

/// The memoized test: `_c$()` for the outermost one (its memo hoisted), `memo(() => test)()`
/// inline.
fn test_call<'a, 'n>(
    ast: &AstBuilder<'a>,
    span: Span,
    test: Expression<'a>,
    hoist: Option<&'n str>,
    memo: Option<&str>,
    hoisted: &mut Option<(&'n str, Expression<'a>)>,
) -> Expression<'a> {
    match hoist {
        Some(name) => {
            *hoisted = Some((name, test));
            call(
                ast,
                span,
                identifier(ast, span, name),
                ArenaVec::new_in(ast),
            )
        }
        None => {
            let memo = memo_thunk(ast, span, test, memo);
            call(ast, span, memo, ArenaVec::new_in(ast))
        }
    }
}

/// `memo(() => { return value; })`, or the bare thunk when `memoWrapper` is off.
fn memo_thunk<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    memo: Option<&str>,
) -> Expression<'a> {
    let thunk = thunk(ast, span, value);
    match memo {
        Some(memo) => call(
            ast,
            span,
            identifier(ast, span, memo),
            ArenaVec::from_value_in(Argument::from(thunk), ast),
        ),
        None => thunk,
    }
}

fn not_not<'a>(ast: &AstBuilder<'a>, span: Span, value: Expression<'a>) -> Expression<'a> {
    let inner = Expression::new_unary_expression(span, UnaryOperator::LogicalNot, value, ast);
    Expression::new_unary_expression(span, UnaryOperator::LogicalNot, inner, ast)
}

fn arrow<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    body: ArenaBox<'a, FunctionBody<'a>>,
) -> Expression<'a> {
    let params = FormalParameters::boxed(
        span,
        FormalParameterKind::ArrowFormalParameters,
        ArenaVec::new_in(ast),
        None,
        ast,
    );
    Expression::new_arrow_function_expression(
        span,
        false,
        None,
        params,
        None,
        ArrowFunctionBody::FunctionBody(body),
        ast,
    )
}

/// `() => { return value; }`, every node spanned `span`.
fn thunk<'a>(ast: &AstBuilder<'a>, span: Span, value: Expression<'a>) -> Expression<'a> {
    arrow(ast, span, return_body(ast, span, Vec::new(), value))
}

/// `{ ...statements; return value; }` as a function body spanned `span`.
pub fn return_body<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    statements: Vec<Statement<'a>>,
    value: Expression<'a>,
) -> ArenaBox<'a, FunctionBody<'a>> {
    let mut body = ArenaVec::with_capacity_in(statements.len() + 1, ast);
    body.extend(statements);
    body.push(Statement::new_return_statement(span, Some(value), ast));
    FunctionBody::boxed(span, ArenaVec::new_in(ast), body, ast)
}

/// `(() => { ...setup; return value; })()`, every node spanned `span`.
pub fn iife<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    setup: Vec<Statement<'a>>,
    value: Expression<'a>,
) -> Expression<'a> {
    let arrow = arrow(ast, span, return_body(ast, span, setup, value));
    call(ast, span, arrow, ArenaVec::new_in(ast))
}

/// The helper imports, then the template declarations, for the top of the module.
pub fn build_prelude<'a>(
    ast: &AstBuilder<'a>,
    imports: &Imports,
    layout: &Layout,
) -> Vec<Statement<'a>> {
    let span = Span::new(0, 0);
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
    for template in &layout.templates {
        // The raw text is printed as is: escape the template delimiters, keep the cooked HTML.
        let raw = template
            .html
            .replace('\\', "\\\\")
            .replace('`', "\\`")
            .replace("${", "\\${");
        let element = TemplateElement::new(
            span,
            TemplateElementValue {
                raw: Str::from_str_in(&raw, ast),
                cooked: Some(Str::from_str_in(&template.html, ast).into()),
            },
            true,
            ast,
        );
        let literal = Expression::new_template_literal(
            span,
            ArenaVec::from_value_in(element, ast),
            ArenaVec::new_in(ast),
            ast,
        );
        let mut arguments = ArenaVec::with_capacity_in(2, ast);
        arguments.push(Argument::from(literal));
        if let Some(flag) = template.flag {
            arguments.push(Argument::from(Expression::new_numeric_literal(
                span,
                f64::from(flag),
                None,
                ast,
            )));
        }
        let init = Expression::new_call_expression_with_pure(
            span,
            identifier(ast, span, "_$template"),
            None,
            arguments,
            false,
            true,
            ast,
        );
        statements.push(var_statement(ast, span, &template.name, init));
    }
    statements
}
