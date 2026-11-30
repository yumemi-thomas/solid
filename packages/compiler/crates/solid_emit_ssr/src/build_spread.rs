//! Builds a spread element's `_$ssrElement` call from its layout, as Babel's SSR
//! `createElement` writes it.
//!
//! Spans: the call, its tag, flag and skip arguments, the children array and thunk, the markup
//! and its thunk the element's; the props object after the last spread the element's, one
//! before a spread that spread's, a props array none; each prop its attribute's; a source's
//! thunk its value's; a static child's `_$ssr` call its container's, a marker its hole's.

use oxc_allocator::Vec as ArenaVec;
use oxc_ast::ast::*;
use oxc_span::{GetSpan, SPAN};

use crate::build::{Cx, arrow, call, identifier, init, string, thunk_of};
use crate::build_component::node;
use crate::{SourceForm, SpreadChild, SpreadLayout, SpreadSource, TailPart};
use solid_props::{getter, init_property};

/// `_$ssrElement("tag", props, children, hydrating[, skip, markup])`.
pub(crate) fn spread_element<'a>(cx: &mut Cx<'_, 'a>, layout: &SpreadLayout<'_>) -> Expression<'a> {
    let ast = cx.ast;
    let span = layout.element.span;
    let mut objects = Vec::with_capacity(layout.sources.len());
    for source in &layout.sources {
        objects.push(match source {
            SpreadSource::Value { value, form } => {
                let value = cx.sources.take(*value);
                match form {
                    SourceForm::Raw => value,
                    SourceForm::Thunk => {
                        let span = value.span();
                        thunk_of(ast, span, value)
                    }
                    SourceForm::Callee => {
                        let Expression::CallExpression(call) = value else {
                            unreachable!("planned as a call");
                        };
                        call.unbox().callee
                    }
                }
            }
            SpreadSource::Object { span, props } => {
                let mut getters = false;
                let mut properties = ArenaVec::with_capacity_in(props.len(), ast);
                for prop in props {
                    properties.push(match prop.value {
                        solid_plan::SpreadValue::Bare => init_property(
                            ast,
                            prop.span,
                            prop.key,
                            Expression::new_boolean_literal(prop.span, true, ast),
                        ),
                        solid_plan::SpreadValue::Text(text) => {
                            init_property(ast, prop.span, prop.key, string(ast, prop.span, text))
                        }
                        solid_plan::SpreadValue::Expression { value, .. } => {
                            let value = cx.sources.take(*value);
                            if prop.getter {
                                getters = true;
                                getter(ast, prop.span, prop.key, Vec::new(), value)
                            } else {
                                init_property(ast, prop.span, prop.key, value)
                            }
                        }
                    });
                }
                // A source object is a props object `hoistProps` may share the shape of.
                let object = Expression::new_object_expression(*span, properties, ast);
                if let Some(registry) = cx.props.as_deref_mut() {
                    registry.site(
                        *span,
                        cx.root,
                        Vec::new(),
                        getters,
                        std::slice::from_ref(&object),
                    );
                }
                object
            }
        });
    }
    let props = if objects.len() == 1 {
        objects.pop().expect("one source")
    } else {
        let elements =
            ArenaVec::from_iter_in(objects.into_iter().map(ArrayExpressionElement::from), ast);
        Expression::new_array_expression(SPAN, elements, ast)
    };
    let mut children = Vec::with_capacity(layout.children.len());
    for child in &layout.children {
        children.push(match child {
            SpreadChild::Text { text, span } => string(ast, *span, text),
            SpreadChild::Marker { text, span } => string(ast, *span, text),
            SpreadChild::Template { name, span } => {
                cx.ssr = true;
                let template = identifier(ast, *span, name);
                call(
                    ast,
                    *span,
                    "_$ssr",
                    ArenaVec::from_value_in(Argument::from(template), ast),
                )
            }
            SpreadChild::Value(value) => init(cx, value, span),
            SpreadChild::Node(layout) => node(cx, layout),
        });
    }
    let children = match children.len() {
        0 => identifier(ast, SPAN, "undefined"),
        1 => children.pop().expect("one child"),
        _ => Expression::new_array_expression(
            span,
            ArenaVec::from_iter_in(children.into_iter().map(ArrayExpressionElement::from), ast),
            ast,
        ),
    };
    let children = if layout.children_thunk {
        thunk_of(ast, span, children)
    } else {
        children
    };
    let mut arguments = ArenaVec::with_capacity_in(6, ast);
    arguments.push(Argument::from(string(ast, span, &layout.element.tag)));
    arguments.push(Argument::from(props));
    arguments.push(Argument::from(children));
    arguments.push(Argument::from(Expression::new_boolean_literal(
        span,
        layout.hydrating,
        ast,
    )));
    let mut refs: Vec<Expression<'a>> = layout
        .refs
        .iter()
        .map(|value| cx.sources.take(*value))
        .collect();
    match &layout.tail {
        Some((skip, parts)) => {
            arguments.push(Argument::from(identifier(ast, span, skip)));
            let markup = if parts.iter().all(|part| matches!(part, TailPart::Text(_))) {
                let text: String = parts
                    .iter()
                    .map(|part| match part {
                        TailPart::Text(text) => text.as_str(),
                        TailPart::Attribute { .. } => unreachable!("all parts are text"),
                    })
                    .collect();
                let text = string(ast, span, &text);
                if refs.is_empty() {
                    text
                } else {
                    // `() => (ref, "markup")`.
                    refs.push(text);
                    concise(cx, span, refs)
                }
            } else {
                let mut concat: Option<Expression<'a>> = None;
                for part in parts {
                    let value = match part {
                        TailPart::Text(text) => string(ast, span, text),
                        TailPart::Attribute { key, value, span } => {
                            let value = cx.sources.take(*value);
                            let mut arguments = ArenaVec::with_capacity_in(2, ast);
                            arguments.push(Argument::from(string(ast, *span, key)));
                            arguments.push(Argument::from(value));
                            call(ast, *span, "_$ssrElementAttribute", arguments)
                        }
                    };
                    concat = Some(match concat {
                        Some(left) => Expression::new_binary_expression(
                            span,
                            left,
                            BinaryOperator::Addition,
                            value,
                            ast,
                        ),
                        None => value,
                    });
                }
                let mut concat = concat.expect("a tail has a part");
                if !refs.is_empty() {
                    // `() => markup + (ref, "")`.
                    refs.push(string(ast, span, ""));
                    let refs = Expression::new_sequence_expression(
                        span,
                        ArenaVec::from_iter_in(refs, ast),
                        ast,
                    );
                    concat = Expression::new_binary_expression(
                        span,
                        concat,
                        BinaryOperator::Addition,
                        refs,
                        ast,
                    );
                }
                arrow(
                    ast,
                    span,
                    ArenaVec::new_in(ast),
                    ArrowFunctionBody::from(concat),
                )
            };
            arguments.push(Argument::from(markup));
        }
        None if !refs.is_empty() => {
            arguments.push(Argument::from(identifier(ast, span, "undefined")));
            refs.push(string(ast, span, ""));
            arguments.push(Argument::from(concise(cx, span, refs)));
        }
        None => {}
    }
    call(ast, span, "_$ssrElement", arguments)
}

/// `() => (a, b, …)`.
fn concise<'a>(
    cx: &Cx<'_, 'a>,
    span: oxc_span::Span,
    values: Vec<Expression<'a>>,
) -> Expression<'a> {
    let ast = cx.ast;
    let sequence =
        Expression::new_sequence_expression(span, ArenaVec::from_iter_in(values, ast), ast);
    arrow(
        ast,
        span,
        ArenaVec::new_in(ast),
        ArrowFunctionBody::from(sequence),
    )
}
