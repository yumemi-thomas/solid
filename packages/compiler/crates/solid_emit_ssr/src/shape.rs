//! What a laid-out root's output looks like to legacy's walks ([`solid_plan::traverse`]): where
//! its source expressions end up, inside which generated functions and statements.
//!
//! Each function here mirrors the one in `build.rs` or `build_component.rs` that writes the code,
//! and must stay in step with it. Escaping adds no function or statement; it wraps a value in
//! `_$escape(...)` or enters it, and leaves a native element (a root of its own) as it is, so a
//! `return` of a source expression here is one the builder returns as it is when it is JSX.

use solid_plan::{
    Body, ComponentChild, ComponentRef, Condition, ExprRef, FragmentChild, Hole, Out, PropEntry,
    PropForm, Shape, ShowTernary, SpreadValue, Step, Stmt,
};

use crate::{
    Attribute, AttributeForm, ChildForm, ChildValue, ComponentLayout, FragmentLayout, Init,
    NodeLayout, OptionArgument, SourceForm, SpreadChild, SpreadLayout, SpreadSource, TailPart,
    TemplateLayout, Value,
};

/// The output of a root: a template's temps as its setup (assigned in a sequence when it is
/// lowered in place), a component's or a fragment's value.
pub(crate) fn node(layout: &NodeLayout<'_>) -> Shape {
    match layout {
        NodeLayout::Template(layout) => template(layout),
        NodeLayout::Component(layout) => value(component(layout)),
        NodeLayout::Fragment(layout) => value(fragment(layout)),
        NodeLayout::Spread(layout) => value(spread(layout)),
    }
}

fn value(value: Out) -> Shape {
    Shape {
        setup: Vec::new(),
        value,
    }
}

/// A node lowered in place inside a component or fragment.
fn in_place(layout: &NodeLayout<'_>) -> Out {
    match layout {
        NodeLayout::Template(layout) => {
            let shape = template(layout);
            let mut items: Vec<Out> = shape
                .setup
                .into_iter()
                .map(|statement| match statement {
                    Stmt::Var(out) | Stmt::Return(out) | Stmt::Expression(out) => out,
                })
                .collect();
            items.push(shape.value);
            Out::Seq(items)
        }
        NodeLayout::Component(layout) => component(layout),
        NodeLayout::Fragment(layout) => fragment(layout),
        NodeLayout::Spread(layout) => spread(layout),
    }
}

/// `build_template`: the temps in order, then the values written in place.
fn template(layout: &TemplateLayout<'_>) -> Shape {
    let setup = layout
        .temps
        .iter()
        .map(|temp| Stmt::Var(init(&temp.init)))
        .collect();
    let values = layout
        .values
        .iter()
        .filter_map(|value| match value {
            Value::Temp { .. } => None,
            Value::Attribute(attribute) => Some(attribute_value(attribute)),
        })
        .collect();
    Shape {
        setup,
        value: Out::Seq(values),
    }
}

fn init(temp: &Init<'_>) -> Out {
    match temp {
        Init::Child {
            value,
            form,
            select,
            ..
        } => select_in(select.is_some(), child(*value, form)),
        Init::Attribute(attribute) => Out::returning(attribute_value(attribute)),
        Init::Ref(value) => Out::source(*value),
        Init::HydrationKey => Out::none(),
        Init::Group(members) => Out::concise(Out::Seq(
            members
                .iter()
                .map(|member| match member {
                    Init::Attribute(attribute) => attribute_value(attribute),
                    member @ Init::Child { .. } => unwrapped(init(member)),
                    Init::HydrationKey
                    | Init::Ref(_)
                    | Init::Group(_)
                    | Init::Component { .. }
                    | Init::Spread { .. }
                    | Init::Select { .. } => {
                        unreachable!("only attribute thunks and text holes group")
                    }
                })
                .collect(),
        )),
        Init::Component { layout, select, .. } => select_in(select.is_some(), component(layout)),
        Init::Spread { layout, select } => select_in(select.is_some(), spread(layout)),
        Init::Select { value, .. } => match value {
            solid_plan::SelectionValue::Expression {
                value,
                confident: None,
                ..
            } => Out::Seq(vec![Out::source(*value)]),
            solid_plan::SelectionValue::Expression { .. }
            | solid_plan::SelectionValue::Bare
            | solid_plan::SelectionValue::Text { .. }
            | solid_plan::SelectionValue::Empty => Out::none(),
        },
    }
}

/// `build::select_in`: `_$ssrIn(_s$, () => value)`, a thunk's body moved into it.
fn select_in(select: bool, out: Out) -> Out {
    if !select {
        return out;
    }
    let thunk = matches!(&out, Out::Function(Body::Expression(_)))
        || matches!(&out, Out::Function(Body::Statements(statements))
            if matches!(statements.as_slice(), [Stmt::Return(_)]));
    if thunk {
        Out::returning(Out::Seq(vec![Out::returning(unwrapped(out))]))
    } else {
        Out::Seq(vec![Out::returning(out)])
    }
}

/// `build_spread::spread_element`: the props sources, the children, then the markup thunk
/// (the tail's expressions, then the refs).
fn spread(layout: &SpreadLayout<'_>) -> Out {
    let mut items = Vec::with_capacity(layout.sources.len() + 2);
    for source in &layout.sources {
        items.push(match source {
            SpreadSource::Value { value, form } => match form {
                SourceForm::Raw => Out::source(*value),
                SourceForm::Thunk => Out::returning(Out::source(*value)),
                SourceForm::Callee => Out::part(*value, vec![Step::Callee]),
            },
            SpreadSource::Object { props, .. } => Out::Seq(
                props
                    .iter()
                    .map(|prop| match prop.value {
                        SpreadValue::Bare | SpreadValue::Text(_) => Out::none(),
                        SpreadValue::Expression { value, .. } if prop.getter => {
                            Out::returning(Out::source(*value))
                        }
                        SpreadValue::Expression { value, .. } => Out::source(*value),
                    })
                    .collect(),
            ),
        });
    }
    let children = Out::Seq(
        layout
            .children
            .iter()
            .map(|child| match child {
                SpreadChild::Text { .. }
                | SpreadChild::Template { .. }
                | SpreadChild::Marker { .. } => Out::none(),
                SpreadChild::Value(value) => init(value),
                SpreadChild::Node(node) => in_place(node),
            })
            .collect(),
    );
    items.push(if layout.children_thunk {
        Out::returning(children)
    } else {
        children
    });
    let mut markup: Vec<Out> = layout
        .tail
        .iter()
        .flat_map(|(_, parts)| parts)
        .filter_map(|part| match part {
            TailPart::Attribute { value, .. } => Some(Out::source(*value)),
            TailPart::Text(_) => None,
        })
        .collect();
    markup.extend(layout.refs.iter().map(|value| Out::source(*value)));
    if !markup.is_empty() {
        items.push(Out::concise(Out::Seq(markup)));
    }
    Out::Seq(items)
}

/// `build::unwrapped`: a thunk's body (a source arrow's as the builder takes it), anything else
/// as it is.
fn unwrapped(out: Out) -> Out {
    match out {
        Out::Source(value, mut steps) => {
            steps.push(Step::Unwrapped);
            Out::Source(value, steps)
        }
        Out::Function(Body::Expression(body)) => *body,
        Out::Function(Body::Statements(mut statements))
            if matches!(statements.as_slice(), [Stmt::Return(_)]) =>
        {
            let Some(Stmt::Return(value)) = statements.pop() else {
                unreachable!("matched above");
            };
            value
        }
        out @ (Out::Clone(..) | Out::Function(_) | Out::Root(_) | Out::Seq(_)) => out,
    }
}

/// `child_form` on a child hole's value.
fn child(value: ChildValue<'_>, form: &ChildForm<'_>) -> Out {
    match (value, form) {
        (ChildValue::TextNode(value), ChildForm::Raw) => Out::Seq(vec![Out::source(value)]),
        (ChildValue::TextNode(value), ChildForm::Thunk) => {
            Out::returning(Out::Seq(vec![Out::source(value)]))
        }
        (ChildValue::TextNode(_), ChildForm::Condition { .. }) => {
            unreachable!("refused in the layout")
        }
        (ChildValue::Source(value), ChildForm::Raw) => Out::source(value),
        (ChildValue::Source(value), ChildForm::Thunk) => Out::returning(Out::source(value)),
        (ChildValue::Source(value), ChildForm::Condition { condition, memo }) => {
            if memo.is_none() {
                return Out::returning(inline_condition(value, &[], condition));
            }
            // `(() => { var _c$ = memo(() => test); return () => value; })()`.
            let mut test = None;
            let rewritten = hoisted_condition(value, &[], condition, &mut test);
            memoized(test.unwrap_or_else(Out::none), rewritten)
        }
        (ChildValue::Show(ternary), ChildForm::Raw) => show_parts(ternary, None),
        (ChildValue::Show(ternary), ChildForm::Thunk) => Out::returning(show_parts(ternary, None)),
        (ChildValue::Show(ternary), ChildForm::Condition { condition, memo }) => {
            match (condition, memo) {
                (
                    Condition::Ternary {
                        booleanize,
                        alternate,
                        ..
                    },
                    Some(_),
                ) => {
                    let test = test_value(ternary.when, Vec::new(), *booleanize);
                    let rewritten = Out::Seq(vec![
                        show_consequent(ternary),
                        show_alternate(ternary, alternate.as_deref()),
                    ]);
                    memoized(test, rewritten)
                }
                (condition, _) => Out::returning(show_inline(ternary, condition)),
            }
        }
    }
}

/// `(() => { var _c$ = memo(() => test); return () => { return value; }; })()`.
fn memoized(test: Out, value: Out) -> Out {
    Out::Function(Body::Statements(vec![
        Stmt::Var(Out::Seq(vec![Out::returning(test)])),
        Stmt::Return(Out::returning(value)),
    ]))
}

/// The ternary with its test memoized inline when the condition memoizes it.
fn show_inline(ternary: &ShowTernary, condition: &Condition) -> Out {
    match condition {
        Condition::Ternary {
            booleanize,
            alternate,
            ..
        } => {
            let test = test_value(ternary.when, Vec::new(), *booleanize);
            Out::Seq(vec![
                Out::Seq(vec![Out::returning(test)]),
                show_consequent(ternary),
                show_alternate(ternary, alternate.as_deref()),
            ])
        }
        Condition::Unchanged | Condition::Chain(_) | Condition::And { .. } => {
            show_parts(ternary, None)
        }
    }
}

/// `when ? consequent : fallback` in source order.
fn show_parts(ternary: &ShowTernary, alternate: Option<&Condition>) -> Out {
    Out::Seq(vec![
        Out::source(ternary.when),
        show_consequent(ternary),
        show_alternate(ternary, alternate),
    ])
}

fn show_consequent(ternary: &ShowTernary) -> Out {
    ternary.body.map_or_else(Out::none, Out::Root)
}

fn show_alternate(ternary: &ShowTernary, condition: Option<&Condition>) -> Out {
    match (ternary.fallback, condition) {
        (Some(fallback), Some(condition)) => inline_condition(fallback, &[], condition),
        (Some(fallback), None) => Out::source(fallback),
        (None, _) => Out::none(),
    }
}

/// `condition_value` with the outermost test hoisted into `test`.
fn hoisted_condition(
    value: ExprRef,
    steps: &[Step],
    condition: &Condition,
    test: &mut Option<Out>,
) -> Out {
    match condition {
        Condition::Unchanged => Out::part(value, steps.to_vec()),
        Condition::Ternary {
            booleanize,
            consequent,
            alternate,
        } => {
            *test = Some(test_value(value, path(steps, Step::Test), *booleanize));
            Out::Seq(vec![
                branch(value, &path(steps, Step::Consequent), consequent.as_deref()),
                branch(value, &path(steps, Step::Alternate), alternate.as_deref()),
            ])
        }
        Condition::Chain(inner) => Out::Seq(vec![
            hoisted_condition(value, &path(steps, Step::Left), inner, test),
            Out::part(value, path(steps, Step::Right)),
        ]),
        Condition::And { bool_left } => {
            let left = path(steps, Step::Left);
            *test = Some(test_value(value, left.clone(), !*bool_left));
            let mut parts = vec![Out::part(value, path(steps, Step::Right))];
            if !*bool_left {
                parts.push(Out::Clone(value, left));
            }
            Out::Seq(parts)
        }
    }
}

/// `attribute_value`: the value inside its helper call (or between its quotes).
fn attribute_value(attribute: &Attribute<'_>) -> Out {
    let value = match &attribute.form {
        AttributeForm::LinkClaim { .. } => return Out::Seq(vec![Out::none()]),
        AttributeForm::Option { value, own, .. } => {
            return Out::Seq(
                std::iter::once(value)
                    .chain(own)
                    .filter_map(|argument| match argument {
                        OptionArgument::Copy(value) => Some(Out::Clone(*value, Vec::new())),
                        OptionArgument::Text(_) | OptionArgument::One => None,
                    })
                    .collect(),
            );
        }
        AttributeForm::Escaped { value, .. }
        | AttributeForm::Nullable { value, .. }
        | AttributeForm::Quoted(value)
        | AttributeForm::StyleObject { value, .. }
        | AttributeForm::StyleSpread { value, .. }
        | AttributeForm::ClassObject { value, .. }
        | AttributeForm::ClassSpread { value, .. } => *value,
    };
    Out::Seq(vec![Out::source(value)])
}

/// `build_component::component`: the props in order, the children last; a ref's setup in an
/// arrow called in place around the call.
fn component(layout: &ComponentLayout<'_>) -> Out {
    let plan = layout.plan;
    let mut setup = Vec::new();
    let mut values = Vec::with_capacity(plan.props.len() + 1);
    for prop in &plan.props {
        match prop {
            PropEntry::Bare { .. } | PropEntry::Text { .. } => {}
            PropEntry::Value { value, form, .. } => values.push(match form {
                PropForm::Static => Out::source(*value),
                PropForm::Getter => Out::returning(Out::source(*value)),
                PropForm::Condition(condition) => {
                    Out::returning(inline_condition(*value, &[], condition))
                }
                PropForm::InlinedCall => Out::Function(Body::Inlined(*value)),
            }),
            PropEntry::Spread { value, dynamic, .. } => values.push(if *dynamic {
                Out::returning(Out::source(*value))
            } else {
                Out::source(*value)
            }),
            PropEntry::Ref { value, kind, .. } => match kind {
                ComponentRef::Direct => values.push(Out::source(*value)),
                // Not written: its expression is not in the output.
                ComponentRef::Dropped => {}
                ComponentRef::Call => setup.push(Stmt::Var(Out::source(*value))),
                // The target's temps are part of the value, in its own order.
                ComponentRef::Assignable | ComponentRef::AssignableOnce { .. } => values.push(
                    Out::Function(Body::Statements(vec![Stmt::Var(Out::source(*value))])),
                ),
            },
        }
    }
    values.push(children(layout));
    let call = Out::Seq(values);
    if setup.is_empty() {
        return call;
    }
    setup.push(Stmt::Return(call));
    Out::Function(Body::Statements(setup))
}

/// `build_component::children`.
fn children(layout: &ComponentLayout<'_>) -> Out {
    let plan = layout.plan;
    let wrap = plan.several_children;
    let mut nodes = layout.children.iter();
    let mut node = || nodes.next().expect("a layout for every node child");
    let expression = |value: ExprRef, condition: Option<&Condition>| match condition {
        Some(condition) => inline_condition(value, &[], condition),
        None => Out::source(value),
    };
    // A dynamic child of several is behind `memo`, or as it is without the helper.
    let several = |out: Out, memo: bool| {
        if memo {
            Out::Seq(vec![Out::returning(out)])
        } else {
            out
        }
    };
    match plan.children.as_slice() {
        [] => Out::none(),
        [ComponentChild::Node(_)] => {
            let (mut statements, value) = split(node());
            statements.push(Stmt::Return(value));
            Out::Function(Body::Statements(statements))
        }
        [child] => match child {
            ComponentChild::Text { .. } => Out::none(),
            ComponentChild::Expression {
                value,
                dynamic,
                condition,
                ..
            } => {
                let out = expression(*value, condition.as_ref());
                if *dynamic { Out::returning(out) } else { out }
            }
            ComponentChild::Spread { value, dynamic, .. } => {
                let out = Out::source(*value);
                if *dynamic { Out::returning(out) } else { out }
            }
            ComponentChild::Node(_) => unreachable!("matched above"),
        },
        children => {
            let memo = wrap && layout.memo;
            let mut elements = Vec::with_capacity(children.len());
            for child in children {
                elements.push(match child {
                    ComponentChild::Text { .. } => Out::none(),
                    ComponentChild::Expression {
                        value,
                        dynamic,
                        condition,
                        ..
                    } => {
                        let out = expression(*value, condition.as_ref());
                        if *dynamic { several(out, memo) } else { out }
                    }
                    ComponentChild::Spread { value, dynamic, .. } => {
                        let out = Out::source(*value);
                        if *dynamic { several(out, memo) } else { out }
                    }
                    ComponentChild::Node(_) => in_place(node()),
                });
            }
            Out::returning(Out::Seq(elements))
        }
    }
}

/// `split_called_arrow` on a node's value: a component's ref setup (through fragments of one
/// child, whose value is their child's) split out of the arrow its call is in.
fn split(layout: &NodeLayout<'_>) -> (Vec<Stmt>, Out) {
    match layout {
        NodeLayout::Component(component) => match self::component(component) {
            Out::Function(Body::Statements(mut statements)) => {
                let Some(Stmt::Return(value)) = statements.pop() else {
                    unreachable!("the arrow returns the call");
                };
                (statements, value)
            }
            call @ (Out::Source(..)
            | Out::Clone(..)
            | Out::Function(_)
            | Out::Root(_)
            | Out::Seq(_)) => (Vec::new(), call),
        },
        NodeLayout::Fragment(fragment)
            if matches!(fragment.plan.children.as_slice(), [FragmentChild::Node(_)]) =>
        {
            split(&fragment.children[0])
        }
        NodeLayout::Template(_) | NodeLayout::Fragment(_) | NodeLayout::Spread(_) => {
            (Vec::new(), in_place(layout))
        }
    }
}

/// `build_component::fragment`.
fn fragment(layout: &FragmentLayout<'_>) -> Out {
    let mut nodes = layout.children.iter();
    let memo = |out: Out| Out::Seq(vec![out]);
    let children = layout
        .plan
        .children
        .iter()
        .map(|child| match child {
            FragmentChild::Text { .. } => Out::none(),
            FragmentChild::Expression { value, hole, .. } => match hole {
                None => Out::source(*value),
                Some(Hole::Condition(condition)) => {
                    memo(Out::returning(inline_condition(*value, &[], condition)))
                }
                Some(Hole::Callee) => memo(Out::part(*value, vec![Step::Callee])),
                Some(Hole::Thunk | Hole::Raw) => memo(Out::returning(Out::source(*value))),
            },
            FragmentChild::Spread { value, dynamic, .. } => {
                if *dynamic {
                    memo(Out::returning(Out::source(*value)))
                } else {
                    Out::source(*value)
                }
            }
            FragmentChild::Node(_) => {
                in_place(nodes.next().expect("a layout for every node child"))
            }
            FragmentChild::Show { ternary, hole, .. } => match hole {
                None => show_parts(ternary, None),
                Some(Hole::Condition(condition)) => {
                    memo(Out::returning(show_inline(ternary, condition)))
                }
                Some(Hole::Thunk | Hole::Raw | Hole::Callee) => {
                    memo(Out::returning(show_parts(ternary, None)))
                }
            },
        })
        .collect();
    Out::Seq(children)
}

fn path(steps: &[Step], step: Step) -> Vec<Step> {
    let mut path = Vec::with_capacity(steps.len() + 1);
    path.extend_from_slice(steps);
    path.push(step);
    path
}

/// A test as `memo(() => test)()` reads it: coerced with `!!` unless it is a boolean.
fn test_value(value: ExprRef, steps: Vec<Step>, booleanize: bool) -> Out {
    let test = Out::part(value, steps);
    if booleanize {
        Out::Seq(vec![test])
    } else {
        test
    }
}

/// `condition_value`: each test memoized inline.
fn inline_condition(value: ExprRef, steps: &[Step], condition: &Condition) -> Out {
    let memo = |test: Out| Out::Seq(vec![Out::returning(test)]);
    match condition {
        Condition::Unchanged => Out::part(value, steps.to_vec()),
        Condition::Ternary {
            booleanize,
            consequent,
            alternate,
        } => Out::Seq(vec![
            memo(test_value(value, path(steps, Step::Test), *booleanize)),
            branch(value, &path(steps, Step::Consequent), consequent.as_deref()),
            branch(value, &path(steps, Step::Alternate), alternate.as_deref()),
        ]),
        Condition::Chain(inner) => Out::Seq(vec![
            inline_condition(value, &path(steps, Step::Left), inner),
            Out::part(value, path(steps, Step::Right)),
        ]),
        Condition::And { bool_left } => {
            let left = path(steps, Step::Left);
            let mut parts = vec![
                memo(test_value(value, left.clone(), !*bool_left)),
                Out::part(value, path(steps, Step::Right)),
            ];
            if !*bool_left {
                // `memo(…)() ? right : left`, the left read again.
                parts.push(Out::Clone(value, left));
            }
            Out::Seq(parts)
        }
    }
}

fn branch(value: ExprRef, steps: &[Step], condition: Option<&Condition>) -> Out {
    match condition {
        Some(condition) => inline_condition(value, steps, condition),
        None => Out::part(value, steps.to_vec()),
    }
}
