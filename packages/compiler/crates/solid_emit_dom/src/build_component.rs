//! Builds component calls and fragments from their layouts.
//!
//! Every generated node carries the span legacy gives it: the call, its props objects and
//! `mergeProps` the element's; each prop its attribute's; the callee's identifiers none.

use oxc_allocator::Vec as ArenaVec;
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_span::{GetSpan, SPAN, Span};
use oxc_str::Ident;
use solid_plan::{Callee, ComponentChild, ComponentRef, FragmentChild, Hole, PropEntry, PropForm};

use crate::build::{
    Built, Sources, assignment_fallback, build_node, call_named, call_with, condition_value,
    identifier, member, named_pattern, parameter, string, take, thunk, thunk_with, var_statement,
};
use crate::{ComponentLayout, FragmentLayout, Label, NodeLayout};

/// `_$createComponent(Callee, props[, name[, location]])`, with the `var _ref$ = call()` setup
/// of its call refs.
pub(crate) fn build_component<'a>(
    ast: &AstBuilder<'a>,
    layout: &ComponentLayout<'_>,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Built<'a> {
    let plan = layout.plan;
    let span = plan.span;
    let callee = build_callee(ast, &plan.callee, sources.this_names);
    let mut setup = Vec::new();
    let mut objects: Vec<Expression<'a>> = Vec::new();
    let mut running = ArenaVec::new_in(ast);
    let mut ref_ids = layout.ref_ids.iter();
    let flush = |running: &mut ArenaVec<'a, ObjectPropertyKind<'a>>,
                 objects: &mut Vec<Expression<'a>>| {
        if !running.is_empty() {
            let properties = std::mem::replace(running, ArenaVec::new_in(ast));
            objects.push(Expression::new_object_expression(span, properties, ast));
        }
    };
    // The ref protocol drops a `ref` written without an expression.
    for prop in plan
        .props
        .iter()
        .filter(|prop| !prop.is_literal_ref() && !prop.is_dropped_ref())
    {
        match prop {
            PropEntry::Bare { name, span } => {
                let value = Expression::new_boolean_literal(*span, true, ast);
                running.push(init_property(ast, *span, name, value));
            }
            PropEntry::Text {
                name,
                span,
                value,
                value_span,
            } => {
                running.push(init_property(
                    ast,
                    *span,
                    name,
                    string(ast, *value_span, value),
                ));
            }
            PropEntry::Value {
                name,
                span,
                value,
                form,
            } => {
                running.push(match form {
                    PropForm::Static => init_property(ast, *span, name, take(sources, *value)),
                    PropForm::Getter => {
                        let (setup, value) = sources.take_returned(*value);
                        getter(ast, *span, name, setup, value)
                    }
                    PropForm::Condition(condition) => {
                        let value = take(sources, *value);
                        let value_span = value.span();
                        let value = condition_value(
                            ast, value_span, value, condition, None, memo, &mut None,
                        );
                        getter(ast, *span, name, Vec::new(), value)
                    }
                    PropForm::InlinedCall => {
                        let statements = sources.take_inlined(ast, *span, *value);
                        getter_with_statements(ast, *span, name, statements)
                    }
                });
            }
            PropEntry::Spread {
                value,
                span,
                dynamic,
            } => {
                flush(&mut running, &mut objects);
                objects.push(if *dynamic {
                    let (setup, value) = sources.take_returned(*value);
                    thunk_with(ast, *span, setup, value)
                } else {
                    take(sources, *value)
                });
            }
            PropEntry::Ref { span, value, kind } => {
                let value = without_ts(take(sources, *value));
                running.push(match kind {
                    ComponentRef::Direct => init_property(ast, *span, "ref", value),
                    ComponentRef::Dropped => unreachable!("a dropped ref is not written"),
                    ComponentRef::Call => {
                        let id = ref_ids.next().expect("a ref id for every call ref");
                        setup.push(var_statement(ast, *span, id, value));
                        let test = Expression::new_logical_expression(
                            *span,
                            callable_test(ast, *span, id),
                            LogicalOperator::And,
                            apply_ref(ast, *span, id),
                            ast,
                        );
                        ref_method(ast, *span, vec![statement(ast, *span, test)])
                    }
                    ComponentRef::Assignable => {
                        let id = ref_ids.next().expect("a ref id for every assignable ref");
                        let fallback =
                            assignment_fallback(ast, *span, &value, identifier(ast, *span, "r$"));
                        let declaration = var_statement(ast, *span, id, value);
                        let test = Expression::new_conditional_expression(
                            *span,
                            callable_test(ast, *span, id),
                            apply_ref(ast, *span, id),
                            fallback,
                            ast,
                        );
                        ref_method(ast, *span, vec![declaration, statement(ast, *span, test)])
                    }
                });
            }
        }
    }
    if let Some(children) = build_children(ast, layout, memo, sources) {
        running.push(children);
    }
    flush(&mut running, &mut objects);
    let props = if !layout.merge && objects.len() == 1 {
        objects.pop().expect("one object")
    } else if objects.is_empty() {
        Expression::new_object_expression(span, ArenaVec::new_in(ast), ast)
    } else {
        call_named(ast, span, "_$mergeProps", objects)
    };
    let mut arguments = vec![callee, props];
    if let Some(Label { name, loc }) = &layout.label {
        arguments.push(string(ast, span, name));
        if let Some(loc) = loc {
            arguments.push(string(ast, span, loc));
        }
    }
    Built {
        value: call_named(ast, span, "_$createComponent", arguments),
        setup,
        span,
    }
}

/// The `children` prop: one child as it is (a getter unless it is static, holding the child's
/// setup), several as an array.
fn build_children<'a>(
    ast: &AstBuilder<'a>,
    layout: &ComponentLayout<'_>,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Option<ObjectPropertyKind<'a>> {
    let plan = layout.plan;
    let span = plan.span;
    // Coverage pragmas print ahead of the getter that takes their span.
    let getter_span = plan.children_pragma.unwrap_or(span);
    let mut nodes = layout.children.iter();
    match plan.children.as_slice() {
        [] => None,
        [child] => {
            let (built, getter_needed) = match child {
                ComponentChild::Text { value, span } => {
                    (Built::value(string(ast, *span, value), *span), false)
                }
                ComponentChild::Expression {
                    value,
                    span,
                    dynamic,
                    condition,
                } => match condition {
                    Some(condition) => {
                        let value = take(sources, *value);
                        let value =
                            condition_value(ast, *span, value, condition, None, memo, &mut None);
                        (Built::value(value, *span), *dynamic)
                    }
                    None if *dynamic => {
                        let (setup, value) = sources.take_returned(*value);
                        let built = Built {
                            value,
                            setup,
                            span: *span,
                        };
                        (built, true)
                    }
                    None => (Built::value(take(sources, *value), *span), false),
                },
                ComponentChild::Spread { value, dynamic, .. } => {
                    let (setup, value) = if *dynamic {
                        sources.take_returned(*value)
                    } else {
                        (Vec::new(), take(sources, *value))
                    };
                    let span = value.span();
                    (Built { value, setup, span }, *dynamic)
                }
                ComponentChild::Node(_) => {
                    let node = nodes.next().expect("a layout for every node child");
                    (split_node(ast, node, memo, sources), true)
                }
            };
            Some(if getter_needed {
                getter(ast, getter_span, "children", built.setup, built.value)
            } else {
                init_property(ast, span, "children", built.value)
            })
        }
        children => {
            let mut elements = ArenaVec::with_capacity_in(children.len(), ast);
            for child in children {
                let value = match child {
                    ComponentChild::Text { value, span } => string(ast, *span, value),
                    ComponentChild::Expression {
                        value,
                        span,
                        dynamic,
                        condition,
                    } => match condition {
                        Some(condition) => {
                            let value = take(sources, *value);
                            let value = condition_value(
                                ast, *span, value, condition, None, memo, &mut None,
                            );
                            if *dynamic {
                                memo_child(ast, Vec::new(), value, memo)
                            } else {
                                value
                            }
                        }
                        None if *dynamic => {
                            let (setup, value) = sources.take_returned(*value);
                            memo_child(ast, setup, value, memo)
                        }
                        None => take(sources, *value),
                    },
                    ComponentChild::Spread { value, dynamic, .. } => {
                        if *dynamic {
                            let (setup, value) = sources.take_returned(*value);
                            memo_child(ast, setup, value, memo)
                        } else {
                            take(sources, *value)
                        }
                    }
                    ComponentChild::Node(_) => {
                        let node = nodes.next().expect("a layout for every node child");
                        split_node(ast, node, memo, sources).in_place(ast)
                    }
                };
                elements.push(ArrayExpressionElement::from(value));
            }
            let array = Expression::new_array_expression(plan.children_span, elements, ast);
            Some(getter(ast, getter_span, "children", Vec::new(), array))
        }
    }
}

/// A node child of a component, its setup kept apart: legacy splits the arrow it calls a
/// lowered fragment in back into setup and value, so a fragment of one node is that node.
fn split_node<'a>(
    ast: &AstBuilder<'a>,
    node: &NodeLayout<'_>,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Built<'a> {
    match node {
        NodeLayout::Fragment(layout) => build_fragment(ast, layout, memo, sources),
        NodeLayout::Template(_)
        | NodeLayout::Component(_)
        | NodeLayout::Native(_)
        | NodeLayout::Root(_) => build_node(ast, node, memo, sources),
    }
}

/// A dynamic child of several: `memo(() => value)`, spanned like the value.
fn memo_child<'a>(
    ast: &AstBuilder<'a>,
    setup: Vec<Statement<'a>>,
    value: Expression<'a>,
    memo: Option<&str>,
) -> Expression<'a> {
    let span = value.span();
    memo_wrap(ast, span, thunk_with(ast, span, setup, value), memo)
}

/// `memo(value)`, or the value itself when `memoWrapper` is off.
fn memo_wrap<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    memo: Option<&str>,
) -> Expression<'a> {
    match memo {
        Some(memo) => call_named(ast, span, memo, vec![value]),
        None => value,
    }
}

/// A fragment's value: `[]`, its one child, or an array of its children. A single node child
/// keeps its setup apart (the caller places it); every other node is called in place.
pub(crate) fn build_fragment<'a>(
    ast: &AstBuilder<'a>,
    layout: &FragmentLayout<'_>,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Built<'a> {
    let plan = layout.plan;
    let mut nodes = layout.children.iter();
    let mut child = |child: &FragmentChild, sources: &mut Sources<'a, '_>| -> Built<'a> {
        match child {
            FragmentChild::Text { value, span } => Built::value(string(ast, *span, value), *span),
            FragmentChild::Expression { value, span, hole } => {
                let value = match hole {
                    None => take(sources, *value),
                    Some(Hole::Condition(condition)) => {
                        let value = take(sources, *value);
                        let value =
                            condition_value(ast, *span, value, condition, None, memo, &mut None);
                        memo_wrap(ast, *span, thunk(ast, *span, value), memo)
                    }
                    Some(Hole::Callee) => {
                        let Expression::CallExpression(call) = take(sources, *value) else {
                            unreachable!("a callee hole is a call");
                        };
                        memo_wrap(ast, *span, call.unbox().callee, memo)
                    }
                    Some(Hole::Thunk | Hole::Raw) => {
                        let (setup, value) = sources.take_returned(*value);
                        memo_wrap(ast, *span, thunk_with(ast, *span, setup, value), memo)
                    }
                };
                Built::value(value, *span)
            }
            FragmentChild::Show {
                ternary,
                span,
                hole,
            } => {
                let value = crate::build::show_ternary(ast, ternary, memo, sources);
                let value = match hole {
                    None => value,
                    Some(Hole::Condition(condition)) => {
                        let value =
                            condition_value(ast, *span, value, condition, None, memo, &mut None);
                        memo_wrap(ast, *span, thunk(ast, *span, value), memo)
                    }
                    Some(Hole::Thunk | Hole::Raw | Hole::Callee) => {
                        memo_wrap(ast, *span, thunk(ast, *span, value), memo)
                    }
                };
                Built::value(value, *span)
            }
            FragmentChild::Spread {
                value,
                span,
                dynamic,
            } => {
                let value = if *dynamic {
                    let (setup, value) = sources.take_returned(*value);
                    memo_wrap(ast, *span, thunk_with(ast, *span, setup, value), memo)
                } else {
                    take(sources, *value)
                };
                Built::value(value, *span)
            }
            FragmentChild::Node(_) => {
                let node = nodes.next().expect("a layout for every node child");
                split_node(ast, node, memo, sources)
            }
        }
    };
    match plan.children.as_slice() {
        [] => Built::value(
            Expression::new_array_expression(plan.span, ArenaVec::new_in(ast), ast),
            plan.span,
        ),
        [only] => child(only, sources),
        children => {
            let mut elements = ArenaVec::with_capacity_in(children.len(), ast);
            for entry in children {
                let value = child(entry, sources).in_place(ast);
                elements.push(ArrayExpressionElement::from(value));
            }
            Built::value(
                Expression::new_array_expression(layout.array_span, elements, ast),
                plan.span,
            )
        }
    }
}

fn build_callee<'a>(
    ast: &AstBuilder<'a>,
    callee: &Callee,
    this_names: &rustc_hash::FxHashMap<oxc_syntax::node::NodeId, String>,
) -> Expression<'a> {
    match callee {
        Callee::BuiltIn(name) => identifier(ast, SPAN, &format!("_${name}")),
        Callee::Identifier(name) => identifier(ast, SPAN, name),
        Callee::Member {
            object,
            property,
            span,
        } => {
            let object = build_callee(ast, object, this_names);
            if is_identifier_key(property) {
                member(ast, *span, object, property)
            } else {
                Expression::new_computed_member_expression(
                    *span,
                    object,
                    string(ast, *span, property),
                    false,
                    ast,
                )
            }
        }
        // Universal output: a root lowered inline captures its own tag's `this`.
        Callee::This { node, span } => match this_names.get(node) {
            Some(name) => identifier(ast, *span, name),
            None => Expression::new_this_expression(*span, ast),
        },
        // A tag's `this` the root's pre-pass replaced: an identifier like any other tag's.
        Callee::CapturedThis { node, .. } => identifier(ast, SPAN, &this_names[node]),
    }
}

/// A ref's target as written, TypeScript wrappers dropped.
#[allow(clippy::wildcard_enum_match_arm)]
fn without_ts(mut value: Expression<'_>) -> Expression<'_> {
    loop {
        value = match value {
            Expression::TSAsExpression(inner) => inner.unbox().expression,
            Expression::TSNonNullExpression(inner) => inner.unbox().expression,
            Expression::TSSatisfiesExpression(inner) => inner.unbox().expression,
            other => return other,
        };
    }
}

fn statement<'a>(ast: &AstBuilder<'a>, span: Span, expression: Expression<'a>) -> Statement<'a> {
    Statement::new_expression_statement(span, expression, ast)
}

/// `typeof id === "function" || Array.isArray(id)`.
fn callable_test<'a>(ast: &AstBuilder<'a>, span: Span, id: &str) -> Expression<'a> {
    let typeof_ref = Expression::new_binary_expression(
        span,
        Expression::new_unary_expression(
            span,
            UnaryOperator::Typeof,
            identifier(ast, span, id),
            ast,
        ),
        BinaryOperator::StrictEquality,
        string(ast, span, "function"),
        ast,
    );
    let is_array = call_with(
        ast,
        span,
        member(ast, span, identifier(ast, span, "Array"), "isArray"),
        vec![identifier(ast, span, id)],
    );
    Expression::new_logical_expression(span, typeof_ref, LogicalOperator::Or, is_array, ast)
}

/// `_$applyRef(id, r$)`.
fn apply_ref<'a>(ast: &AstBuilder<'a>, span: Span, id: &str) -> Expression<'a> {
    call_named(
        ast,
        span,
        "_$applyRef",
        vec![identifier(ast, span, id), identifier(ast, span, "r$")],
    )
}

fn key<'a>(ast: &AstBuilder<'a>, span: Span, name: &str, identifier: bool) -> PropertyKey<'a> {
    if identifier {
        PropertyKey::new_static_identifier(span, Ident::from_str_in(name, ast), ast)
    } else {
        PropertyKey::new_static_string_literal(
            span,
            oxc_str::Str::from_str_in(name, ast),
            None,
            ast,
        )
    }
}

/// `name: value`.
pub(crate) fn init_property<'a>(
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
pub(crate) fn getter<'a>(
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
fn getter_with_statements<'a>(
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

/// `ref(r$) { ...statements }`.
fn ref_method<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    statements: Vec<Statement<'a>>,
) -> ObjectPropertyKind<'a> {
    let param = parameter(ast, span, named_pattern(ast, span, "r$"));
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
fn is_identifier_key(name: &str) -> bool {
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
