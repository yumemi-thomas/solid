//! Builds component calls and fragments from their layouts, as Babel's SSR `transformComponent`
//! and the shared `transformFragmentChildren` write them.
//!
//! Every generated node carries the span legacy gives it: the call, its props objects, the
//! `children` property and `mergeProps` the element's; each prop its attribute's; a dynamic
//! child's thunk and memo its container's; the callee's identifiers none.
//!
//! The props object is the one every output mode writes (getters, refs, spreads, conditions), so
//! these helpers mirror `solid_emit_dom`'s; the call, the ref setup and the children differ.

use oxc_allocator::{CloneIn, GetAllocator, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_span::{GetSpan, SPAN, Span};
use oxc_str::Ident;
use solid_plan::{Callee, ComponentChild, ComponentRef, FragmentChild, Hole, PropEntry, PropForm};

use crate::build::{
    Cx, arrow, call_expression as call, identifier, show_ternary, string, template_in_place,
    thunk_of,
};
use crate::component::children_getter;
use crate::condition::{condition_value, not_not};
use crate::{ComponentLayout, FragmentLayout, Label, NodeLayout};

/// A node lowered in place, as the value its parent holds.
pub(crate) fn node<'a>(cx: &mut Cx<'_, 'a>, layout: &NodeLayout<'_>) -> Expression<'a> {
    match layout {
        NodeLayout::Template(template) => template_in_place(cx, template),
        NodeLayout::Spread(spread) => crate::build_spread::spread_element(cx, spread),
        NodeLayout::Component(component) => self::component(cx, component),
        NodeLayout::Fragment(fragment) => self::fragment(cx, fragment),
    }
}

/// `Comp(props)`, or `_$createComponent(Comp, props, "Comp"[, "loc"])`; with the
/// `var _ref$ = call()` setup of its call refs, `(() => { …; return call; })()`.
pub(crate) fn component<'a>(cx: &mut Cx<'_, 'a>, layout: &ComponentLayout<'_>) -> Expression<'a> {
    let ast = cx.ast;
    let plan = layout.plan;
    let span = plan.span;
    let callee = build_callee(
        ast,
        &plan.callee,
        cx.this_names,
        cx.callees.get(&plan.node).copied(),
    );
    let mut setup = Vec::new();
    let mut objects: Vec<Expression<'a>> = Vec::new();
    let mut running = ArenaVec::new_in(ast);
    let mut ref_ids = layout.ref_ids.iter();
    // For `hoistProps`: the refs called in the setup, and whether a getter is written.
    let mut call_refs: Vec<&str> = Vec::new();
    let mut getters = false;
    let flush = |running: &mut ArenaVec<'a, ObjectPropertyKind<'a>>,
                 objects: &mut Vec<Expression<'a>>| {
        if !running.is_empty() {
            let properties = std::mem::replace(running, ArenaVec::new_in(ast));
            objects.push(Expression::new_object_expression(span, properties, ast));
        }
    };
    for prop in plan.props.iter().filter(|prop| !prop.is_dropped_ref()) {
        match prop {
            PropEntry::Bare { name, span } => {
                let value = Expression::new_boolean_literal(*span, true, ast);
                running.push(init_property(ast, *span, name, value));
            }
            PropEntry::Text {
                name, span, value, ..
            } => {
                running.push(init_property(ast, *span, name, string(ast, *span, value)));
            }
            PropEntry::Value {
                name,
                span,
                value,
                form,
            } => {
                let value = cx.sources.take(*value);
                getters |= *form != PropForm::Static;
                running.push(match form {
                    PropForm::Static => init_property(ast, *span, name, value),
                    PropForm::Getter => getter(ast, *span, name, value),
                    PropForm::Condition(condition) => {
                        let value_span = value.span();
                        let value = condition_value(ast, value_span, value, condition, cx.memo);
                        getter(ast, *span, name, value)
                    }
                    PropForm::InlinedCall => {
                        getter_with_statements(ast, *span, name, inlined(ast, *span, value))
                    }
                });
            }
            PropEntry::Spread {
                value,
                span,
                dynamic,
            } => {
                flush(&mut running, &mut objects);
                let value = cx.sources.take(*value);
                objects.push(if *dynamic {
                    thunk_of(ast, *span, value)
                } else {
                    value
                });
            }
            PropEntry::Ref { span, value, kind } => {
                let value = without_ts(cx.sources.take(*value));
                running.push(match kind {
                    ComponentRef::Direct => init_property(ast, *span, "ref", value),
                    ComponentRef::Dropped => unreachable!("a dropped ref is not written"),
                    ComponentRef::Call => {
                        let id = ref_ids.next().expect("a ref id for every call ref");
                        call_refs.push(id);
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
                        if let Some(props) = cx.props.as_deref_mut()
                            && let Expression::Identifier(target) = &value
                        {
                            // `target = r$` writes the binding too.
                            props.generated_write(target.reference_id.get());
                        }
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
    if let Some(children) = children(cx, layout) {
        getters |= matches!(&children, ObjectPropertyKind::ObjectProperty(property)
            if property.kind == PropertyKind::Get);
        running.push(children);
    }
    flush(&mut running, &mut objects);
    // No props: one empty object, a site like any other (it has nothing to hoist).
    let empty = objects.is_empty();
    if empty {
        objects.push(Expression::new_object_expression(
            span,
            ArenaVec::new_in(ast),
            ast,
        ));
    }
    if let Some(props) = cx.props.as_deref_mut() {
        let call_refs = call_refs
            .into_iter()
            .map(|id| Ident::from_str_in(id, ast).as_str())
            .collect();
        props.site(span, cx.root, call_refs, getters, &objects);
    }
    let props = if empty || (!layout.merge && objects.len() == 1) {
        objects.pop().expect("one object")
    } else {
        call_named(ast, span, "_$mergeProps", objects)
    };
    let value = match &layout.label {
        // Babel's SSR inlines `createComponent(Comp, props)` to `Comp(props)`, except where the
        // wrapper carries the tag.
        Some(Label { name, loc }) => {
            let mut arguments = vec![callee, props, string(ast, span, name)];
            if let Some(loc) = loc {
                arguments.push(string(ast, span, loc));
            }
            call_named(ast, span, "_$createComponent", arguments)
        }
        None => call(
            ast,
            span,
            callee,
            ArenaVec::from_value_in(Argument::from(props), ast),
        ),
    };
    if setup.is_empty() {
        return value;
    }
    setup.push(Statement::new_return_statement(span, Some(value), ast));
    call(
        ast,
        span,
        block_arrow(ast, span, setup),
        ArenaVec::new_in(ast),
    )
}

/// Babel's SSR `transformComponentChildren`: the `children` prop, a getter whose body is the
/// value's (a thunk's or memo's body, or `return value`) unless the one child is static.
fn children<'a>(
    cx: &mut Cx<'_, 'a>,
    layout: &ComponentLayout<'_>,
) -> Option<ObjectPropertyKind<'a>> {
    let ast = cx.ast;
    let plan = layout.plan;
    let span = plan.span;
    // Coverage pragmas print ahead of the getter that takes their span.
    let getter_span = plan.children_pragma.unwrap_or(span);
    let wrap = plan.several_children;
    let mut nodes = layout.children.iter();
    let value = match plan.children.as_slice() {
        [] => return None,
        [ComponentChild::Node(_)] => {
            // An element, component or fragment is the body of a getter, a ref's setup split
            // out of the arrow it is called in.
            let value = node(cx, nodes.next().expect("a layout for every node child"));
            let value_span = value.span();
            let (mut statements, value) = split_called_arrow(value);
            statements.push(Statement::new_return_statement(
                value_span,
                Some(value),
                ast,
            ));
            return Some(getter_with_statements(
                ast,
                getter_span,
                "children",
                statements,
            ));
        }
        [only] => child_value(cx, only, wrap),
        children => {
            let mut elements = ArenaVec::with_capacity_in(children.len(), ast);
            for child in children {
                let value = match child {
                    ComponentChild::Node(_) => {
                        node(cx, nodes.next().expect("a layout for every node child"))
                    }
                    ComponentChild::Text { .. }
                    | ComponentChild::Expression { .. }
                    | ComponentChild::Spread { .. } => child_value(cx, child, wrap),
                };
                elements.push(ArrayExpressionElement::from(value));
            }
            Expression::new_array_expression(plan.children_span, elements, ast)
        }
    };
    Some(if children_getter(plan) {
        getter_with_statements(
            ast,
            getter_span,
            "children",
            getter_statements(ast, span, value),
        )
    } else {
        init_property(ast, span, "children", value)
    })
}

/// A text, expression or spread child's value: a dynamic one behind `() => value`, and behind
/// `memo` too when Babel wraps (it counts more than one child), the bare value when it wraps
/// without a memo helper.
fn child_value<'a>(cx: &mut Cx<'_, 'a>, child: &ComponentChild, wrap: bool) -> Expression<'a> {
    let ast = cx.ast;
    let (value, span) = match child {
        ComponentChild::Text { value, span } => return string(ast, *span, value),
        ComponentChild::Expression {
            value,
            span,
            dynamic,
            condition,
        } => {
            let value = cx.sources.take(*value);
            if !*dynamic {
                return value;
            }
            let value = match condition {
                Some(condition) => condition_value(ast, *span, value, condition, cx.memo),
                None => value,
            };
            (value, *span)
        }
        ComponentChild::Spread {
            value,
            span,
            dynamic,
        } => {
            let value = cx.sources.take(*value);
            if !*dynamic {
                return value;
            }
            (value, *span)
        }
        ComponentChild::Node(_) => unreachable!("built from its layout"),
    };
    match (wrap, cx.memo) {
        (false, _) => thunk_of(ast, span, value),
        (true, None) => value,
        (true, Some(memo)) => memo_call(ast, span, memo, thunk_of(ast, span, value)),
    }
}

/// The statements of the `children` getter: a call whose first argument is a function gives
/// that function's body (Babel unwraps `memo(fn)` so), a function its body, anything else
/// `return value`.
#[allow(clippy::wildcard_enum_match_arm)]
fn getter_statements<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
) -> Vec<Statement<'a>> {
    let function = match value {
        Expression::CallExpression(call)
            if matches!(
                call.arguments.first(),
                Some(Argument::ArrowFunctionExpression(_) | Argument::FunctionExpression(_))
            ) =>
        {
            match call.unbox().arguments.into_iter().next() {
                Some(Argument::ArrowFunctionExpression(arrow)) => {
                    Expression::ArrowFunctionExpression(arrow)
                }
                Some(Argument::FunctionExpression(function)) => {
                    Expression::FunctionExpression(function)
                }
                _ => unreachable!("the first argument is a function"),
            }
        }
        other => other,
    };
    match function {
        Expression::ArrowFunctionExpression(arrow) => match arrow.unbox().body {
            ArrowFunctionBody::FunctionBody(body) => body.unbox().statements.into_iter().collect(),
            body => vec![Statement::new_return_statement(
                span,
                Some(body.into_expression()),
                ast,
            )],
        },
        Expression::FunctionExpression(function) => function
            .unbox()
            .body
            .map(|body| body.unbox().statements.into_iter().collect())
            .unwrap_or_default(),
        other => vec![Statement::new_return_statement(span, Some(other), ast)],
    }
}

/// `(() => { ...setup; return value; })()` (a component's ref setup) split into its setup and
/// value; anything else has no setup.
#[allow(clippy::wildcard_enum_match_arm)]
fn split_called_arrow(value: Expression<'_>) -> (Vec<Statement<'_>>, Expression<'_>) {
    let called = matches!(&value, Expression::CallExpression(call)
    if call.arguments.is_empty()
        && !call.optional
        && matches!(&call.callee, Expression::ArrowFunctionExpression(arrow)
            if arrow.params.items.is_empty()
                && arrow.params.rest.is_none()
                && !arrow.r#async
                && arrow.get_function_body().is_some_and(|body| matches!(
                    body.statements.last(),
                    Some(Statement::ReturnStatement(last)) if last.argument.is_some()
                ))));
    if !called {
        return (Vec::new(), value);
    }
    let Expression::CallExpression(call) = value else {
        unreachable!("checked above");
    };
    let Expression::ArrowFunctionExpression(arrow) = call.unbox().callee else {
        unreachable!("checked above");
    };
    let ArrowFunctionBody::FunctionBody(body) = arrow.unbox().body else {
        unreachable!("checked above");
    };
    let mut statements: Vec<Statement<'_>> = body.unbox().statements.into_iter().collect();
    let Some(Statement::ReturnStatement(last)) = statements.pop() else {
        unreachable!("checked above");
    };
    let value = last.unbox().argument.expect("checked above");
    (statements, value)
}

/// A fragment's value: `[]`, its one child, or an array of its children spanned like the
/// fragment.
pub(crate) fn fragment<'a>(cx: &mut Cx<'_, 'a>, layout: &FragmentLayout<'_>) -> Expression<'a> {
    let ast = cx.ast;
    let plan = layout.plan;
    let mut nodes = layout.children.iter();
    let mut values = Vec::with_capacity(plan.children.len());
    for child in &plan.children {
        let value = match child {
            FragmentChild::Text { value, span } => string(ast, *span, value),
            FragmentChild::Expression { value, span, hole } => {
                let value = cx.sources.take(*value);
                let thunk = match hole {
                    None => value,
                    Some(Hole::Condition(condition)) => {
                        let value = condition_value(ast, *span, value, condition, cx.memo);
                        thunk_of(ast, *span, value)
                    }
                    Some(Hole::Callee) => {
                        let Expression::CallExpression(call) = value else {
                            unreachable!("a callee hole is a call");
                        };
                        call.unbox().callee
                    }
                    Some(Hole::Thunk | Hole::Raw) => thunk_of(ast, *span, value),
                };
                match hole {
                    None => thunk,
                    Some(_) => memo_wrap(ast, *span, thunk, cx.memo),
                }
            }
            FragmentChild::Spread {
                value,
                span,
                dynamic,
            } => {
                let value = cx.sources.take(*value);
                if *dynamic {
                    memo_wrap(ast, *span, thunk_of(ast, *span, value), cx.memo)
                } else {
                    value
                }
            }
            FragmentChild::Node(_) => {
                node(cx, nodes.next().expect("a layout for every node child"))
            }
            FragmentChild::Show {
                ternary,
                span,
                hole,
            } => {
                let value = show_ternary(cx, ternary);
                match hole {
                    None => value,
                    Some(Hole::Condition(condition)) => {
                        let value = condition_value(ast, *span, value, condition, cx.memo);
                        memo_wrap(ast, *span, thunk_of(ast, *span, value), cx.memo)
                    }
                    Some(Hole::Thunk | Hole::Raw | Hole::Callee) => {
                        memo_wrap(ast, *span, thunk_of(ast, *span, value), cx.memo)
                    }
                }
            }
        };
        values.push(value);
    }
    match values.len() {
        0 => Expression::new_array_expression(plan.span, ArenaVec::new_in(ast), ast),
        1 => values.pop().expect("one value"),
        _ => Expression::new_array_expression(
            plan.span,
            ArenaVec::from_iter_in(values.into_iter().map(ArrayExpressionElement::from), ast),
            ast,
        ),
    }
}

/// `memo(value)`, or the value itself when `memoWrapper` is off.
fn memo_wrap<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    memo: Option<&str>,
) -> Expression<'a> {
    match memo {
        Some(memo) => memo_call(ast, span, memo, value),
        None => value,
    }
}

fn memo_call<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    memo: &str,
    value: Expression<'a>,
) -> Expression<'a> {
    call_named(ast, span, memo, vec![value])
}

/// The statements of a zero-argument arrow called in place, for a getter's body: its block, or
/// `return` of its expression.
#[allow(clippy::wildcard_enum_match_arm)]
fn inlined<'a>(ast: &AstBuilder<'a>, span: Span, value: Expression<'a>) -> Vec<Statement<'a>> {
    let Expression::CallExpression(called) = value else {
        unreachable!("planned as a call");
    };
    let Expression::ArrowFunctionExpression(arrow) = called.unbox().callee else {
        unreachable!("planned as an arrow call");
    };
    match arrow.unbox().body {
        ArrowFunctionBody::FunctionBody(body) => body.unbox().statements.into_iter().collect(),
        body => vec![Statement::new_return_statement(
            span,
            Some(body.into_expression()),
            ast,
        )],
    }
}

/// The callee: `reference` is the tag's (its member's object's), which the identifier written for
/// it keeps.
fn build_callee<'a>(
    ast: &AstBuilder<'a>,
    callee: &Callee,
    this_names: &rustc_hash::FxHashMap<oxc_syntax::node::NodeId, String>,
    reference: Option<oxc_semantic::ReferenceId>,
) -> Expression<'a> {
    match callee {
        Callee::BuiltIn(name) => identifier(ast, SPAN, &format!("_${name}")),
        Callee::Identifier(name) => {
            let identifier = IdentifierReference::new(SPAN, Ident::from_str_in(name, ast), ast);
            identifier.reference_id.set(reference);
            Expression::Identifier(oxc_allocator::Box::new_in(identifier, ast))
        }
        Callee::Member {
            object,
            property,
            span,
        } => {
            let object = build_callee(ast, object, this_names, reference);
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
        Callee::This { span, .. } => Expression::new_this_expression(*span, ast),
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

/// `target = r$` for an assignable ref, guarded when the member is optional.
#[allow(clippy::wildcard_enum_match_arm)]
fn assignment_fallback<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: &Expression<'a>,
    element: Expression<'a>,
) -> Expression<'a> {
    let allocator = ast.allocator();
    let assign = |target: AssignmentTarget<'a>, element: Expression<'a>| {
        Expression::new_assignment_expression(
            span,
            AssignmentOperator::Assign,
            target,
            element,
            ast,
        )
    };
    let guarded = |member: &oxc_allocator::Box<'a, StaticMemberExpression<'a>>,
                   element: Expression<'a>| {
        let Expression::Identifier(object) = &member.object else {
            unreachable!("planned only with an identifier object");
        };
        let test = not_not(ast, span, reference_to(ast, span, object));
        let mut target = member.clone_in_with_semantic_ids(allocator);
        target.optional = false;
        let assignment = assign(AssignmentTarget::StaticMemberExpression(target), element);
        Expression::new_logical_expression(span, test, LogicalOperator::And, assignment, ast)
    };
    match value {
        Expression::Identifier(identifier) => assign(
            AssignmentTarget::AssignmentTargetIdentifier(oxc_allocator::Box::new_in(
                copy_reference(ast, identifier.span, identifier),
                ast,
            )),
            element,
        ),
        Expression::StaticMemberExpression(member) if member.optional => guarded(member, element),
        Expression::StaticMemberExpression(member) => assign(
            AssignmentTarget::StaticMemberExpression(member.clone_in_with_semantic_ids(allocator)),
            element,
        ),
        Expression::ComputedMemberExpression(member) => assign(
            AssignmentTarget::ComputedMemberExpression(
                member.clone_in_with_semantic_ids(allocator),
            ),
            element,
        ),
        // `ref={a?.b}`: `!!a && (a.b = r$)`.
        Expression::ChainExpression(chain) => {
            let ChainElement::StaticMemberExpression(member) = &chain.expression else {
                unreachable!("planned only for an optional member");
            };
            guarded(member, element)
        }
        _ => unreachable!("planned only for an assignable target"),
    }
}

/// Another reference to what `identifier` reads, spanned `span`: the same reference, which
/// `hoistProps` resolves.
fn copy_reference<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    identifier: &IdentifierReference<'a>,
) -> IdentifierReference<'a> {
    let copy = IdentifierReference::new(span, identifier.name, ast);
    copy.reference_id.set(identifier.reference_id.get());
    copy
}

fn reference_to<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    identifier: &IdentifierReference<'a>,
) -> Expression<'a> {
    Expression::Identifier(oxc_allocator::Box::new_in(
        copy_reference(ast, span, identifier),
        ast,
    ))
}

fn statement<'a>(ast: &AstBuilder<'a>, span: Span, expression: Expression<'a>) -> Statement<'a> {
    Statement::new_expression_statement(span, expression, ast)
}

/// `var name = init;`, every node spanned `span`.
fn var_statement<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    init: Expression<'a>,
) -> Statement<'a> {
    crate::build::var_declaration(
        ast,
        span,
        [(Ident::from_str_in(name, ast).as_str(), Some(init))],
    )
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
    let is_array = call(
        ast,
        span,
        member(ast, span, identifier(ast, span, "Array"), "isArray"),
        ArenaVec::from_value_in(Argument::from(identifier(ast, span, id)), ast),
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

/// `callee(...arguments)`, the callee an identifier, every node spanned `span`.
fn call_named<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: &str,
    arguments: Vec<Expression<'a>>,
) -> Expression<'a> {
    call(
        ast,
        span,
        identifier(ast, span, callee),
        ArenaVec::from_iter_in(arguments.into_iter().map(Argument::from), ast),
    )
}

/// `() => { ...statements }`, every node spanned `span`.
fn block_arrow<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    statements: Vec<Statement<'a>>,
) -> Expression<'a> {
    let body = FunctionBody::boxed(
        span,
        ArenaVec::new_in(ast),
        ArenaVec::from_iter_in(statements, ast),
        ast,
    );
    arrow(
        ast,
        span,
        ArenaVec::new_in(ast),
        ArrowFunctionBody::FunctionBody(body),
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
pub(crate) fn property<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    value: Expression<'a>,
) -> ObjectPropertyKind<'a> {
    init_property(ast, span, name, value)
}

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
    let params = FormalParameters::boxed(
        span,
        FormalParameterKind::FormalParameter,
        ArenaVec::from_iter_in(params, ast),
        None,
        ast,
    );
    let body = FunctionBody::boxed(
        span,
        ArenaVec::new_in(ast),
        ArenaVec::from_iter_in(statements, ast),
        ast,
    );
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

/// `get name() { return value; }`.
pub(crate) fn getter<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    value: Expression<'a>,
) -> ObjectPropertyKind<'a> {
    let statements = vec![Statement::new_return_statement(span, Some(value), ast)];
    getter_with_statements(ast, span, name, statements)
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
