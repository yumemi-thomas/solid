//! What a laid-out root's output looks like to legacy's walks ([`solid_plan::traverse`]): where
//! its source expressions end up, inside which generated functions and statements.
//!
//! Each function here mirrors the one in `build.rs` or `build_component.rs` that writes the code,
//! and must stay in step with it: a `return` of a source expression here is a place where the
//! builder takes the expression with [`Sources::take_returned`](crate::build::Sources), since a
//! root returned from a generated function is lowered with its setup in that function's body.

use solid_plan::{
    Body, ComponentChild, ComponentRef, Condition, ExprRef, FragmentChild, Hole, Out, PropEntry,
    PropForm, Shape, ShowTernary, Step, Stmt,
};

use crate::{
    AttrValue, ComponentLayout, EffectCall, EventCall, EventForm, FragmentLayout, HoleValue,
    InsertCall, NodeLayout, Operation, RootLayout,
};

/// The output of a node lowered on its own: a template root, a component call or a fragment
/// (whose setup stays in place).
pub(crate) fn node(node: &NodeLayout<'_>) -> Shape {
    match node {
        NodeLayout::Template(layout) => template(layout),
        NodeLayout::Native(layout) => crate::universal::shape(layout),
        NodeLayout::Component(layout) => component(layout),
        NodeLayout::Fragment(layout) => Shape {
            setup: Vec::new(),
            value: in_place(fragment(layout)),
        },
        // Lowered in place where the traversal meets it (legacy hoists the setup of one a
        // generated getter returns into the getter, which holds the same source expressions in
        // the same order: a universal root's value holds none when it has setup).
        NodeLayout::Root(key) => value(Out::Root(*key)),
    }
}

/// Whether a node lowered on its own has setup statements.
pub(crate) fn has_setup(node: &NodeLayout<'_>) -> bool {
    match node {
        NodeLayout::Template(layout) => layout.has_setup(),
        NodeLayout::Native(layout) => layout.has_setup(),
        NodeLayout::Component(layout) => layout.plan.props.iter().any(|prop| {
            matches!(
                prop,
                PropEntry::Ref {
                    kind: ComponentRef::Call,
                    ..
                }
            )
        }),
        NodeLayout::Fragment(_) => false,
        NodeLayout::Root(_) => {
            unreachable!("only asked of a root's own layout or a universal hole's")
        }
    }
}

/// What a root that holds no other root needs to tell: whether it has setup.
pub(crate) fn setup_only(node: &NodeLayout<'_>) -> Shape {
    Shape {
        setup: if has_setup(node) {
            vec![Stmt::Var(Out::none())]
        } else {
            Vec::new()
        },
        value: Out::none(),
    }
}

/// The value with its setup in an arrow called at once.
pub(crate) fn in_place(shape: Shape) -> Out {
    if shape.setup.is_empty() {
        return shape.value;
    }
    let mut statements = shape.setup;
    statements.push(Stmt::Return(shape.value));
    Out::Function(Body::Statements(statements))
}

pub(crate) fn value(value: Out) -> Shape {
    Shape {
        setup: Vec::new(),
        value,
    }
}

/// `build_template`.
fn template(layout: &RootLayout<'_>) -> Shape {
    if !layout.has_setup() {
        return value(Out::none());
    }
    // `var _el$ = _tmpl$()`; the walks hold no source.
    let mut setup = vec![Stmt::Var(Out::none())];
    for operation in &layout.operations {
        match operation {
            Operation::ClaimElement { .. } | Operation::OwnerContext { .. } => {}
            Operation::Insert(insert) => setup.push(Stmt::Expression(scoped(insert))),
            Operation::InsertNode(insert) => {
                setup.push(Stmt::Expression(in_place(node(&insert.node))));
            }
            Operation::Write(write) => setup.push(Stmt::Expression(attr_out(&write.value))),
            Operation::Event(event) => setup.push(Stmt::Expression(event_out(event))),
            Operation::Ref(reference) => setup.push(ref_statement(reference)),
            Operation::Effect(effect) => setup.push(Stmt::Expression(effect_out(effect))),
            Operation::Spread(spread) => setup.push(Stmt::Expression(spread_out(spread))),
        }
    }
    Shape {
        setup,
        value: Out::none(),
    }
}

/// `ref_statements`: where the ref's value goes.
pub(crate) fn ref_statement(reference: &crate::RefCall) -> Stmt {
    match reference.ref_id {
        // `_$ref(() => value, el)`.
        None => Stmt::Expression(Out::returning(Out::source(reference.value))),
        // `var _ref$ = value;` and its test.
        Some(_) => Stmt::Var(Out::source(reference.value)),
    }
}

/// `insert_statement`: the hole's value, in `_$scope(...)` when hydrating.
pub(crate) fn scoped(insert: &InsertCall<'_>) -> Out {
    let value = hole(insert);
    match insert.scope {
        None => value,
        Some(crate::Scope::Function) => Out::Seq(vec![value]),
        // `_$scope(() => { return value(); })`.
        Some(crate::Scope::Call) => Out::Seq(vec![Out::returning(Out::Seq(vec![value]))]),
    }
}

/// `hole_value`.
fn hole(insert: &InsertCall<'_>) -> Out {
    let value = match insert.value {
        HoleValue::Source(value) => value,
        HoleValue::Show(ternary) => return show_hole(ternary, &insert.shape),
    };
    match &insert.shape {
        crate::Shape::Raw => Out::source(value),
        crate::Shape::Thunk => Out::returning(Out::source(value)),
        crate::Shape::Callee => Out::part(value, vec![Step::Callee]),
        // The root in place: its arrow is the function.
        crate::Shape::LoweredCallee => Out::source(value),
        crate::Shape::Condition {
            condition,
            memoized,
        } => {
            if memoized.is_none() {
                return Out::returning(inline_condition(value, &[], condition));
            }
            // `(() => { var _c$ = memo(() => test); return () => value; })()`.
            let mut test = None;
            let rewritten = hoisted_condition(value, &[], condition, &mut test);
            let test = test.unwrap_or_else(Out::none);
            Out::Function(Body::Statements(vec![
                Stmt::Var(Out::Seq(vec![Out::returning(test)])),
                Stmt::Return(Out::returning(rewritten)),
            ]))
        }
    }
}

/// A lowered `<Show>`'s ternary as a hole: `test ? consequent : alternate` in source order.
fn show_hole(ternary: &ShowTernary, shape: &crate::Shape) -> Out {
    match shape {
        crate::Shape::Raw => show_parts(ternary, None),
        crate::Shape::Thunk | crate::Shape::Callee | crate::Shape::LoweredCallee => {
            Out::returning(show_parts(ternary, None))
        }
        crate::Shape::Condition {
            condition,
            memoized,
        } => match (condition, memoized) {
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
                Out::Function(Body::Statements(vec![
                    Stmt::Var(Out::Seq(vec![Out::returning(test)])),
                    Stmt::Return(Out::returning(rewritten)),
                ]))
            }
            (condition, _) => Out::returning(show_inline(ternary, condition)),
        },
    }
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

fn path(steps: &[Step], step: Step) -> Vec<Step> {
    let mut path = Vec::with_capacity(steps.len() + 1);
    path.extend_from_slice(steps);
    path.push(step);
    path
}

/// A test as `memo(() => test)()` would read it: coerced with `!!` unless it is a boolean.
fn test_value(value: ExprRef, steps: Vec<Step>, booleanize: bool) -> Out {
    let test = Out::part(value, steps);
    if booleanize {
        Out::Seq(vec![test])
    } else {
        test
    }
}

/// `condition_value` without a hoisted memo: each test memoized inline.
pub(crate) fn inline_condition(value: ExprRef, steps: &[Step], condition: &Condition) -> Out {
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
                // `_c$() ? right : left`, the left read again.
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

/// `event_statements`.
fn event_out(event: &EventCall) -> Out {
    let value = event.value;
    let strict = |out: Out, wrap: bool| if wrap { Out::concise(out) } else { out };
    let element = |index| Out::part(value, vec![Step::Element(index)]);
    match &event.form {
        EventForm::DelegatedBound { strict: wrap, data } => {
            let mut parts = vec![strict(element(0), *wrap)];
            if let Some(wrap) = data {
                parts.push(strict(element(1), *wrap));
            }
            Out::Seq(parts)
        }
        EventForm::Delegated | EventForm::Listener => Out::source(value),
        EventForm::DelegatedHelper { strict: wrap } | EventForm::Helper { strict: wrap } => {
            strict(Out::source(value), *wrap)
        }
        EventForm::ListenerBound { data, strict: wrap } => {
            if *data {
                // `e => handler(data, e)`.
                Out::returning(Out::Seq(vec![element(0), element(1)]))
            } else {
                strict(element(0), *wrap)
            }
        }
    }
}

/// `attr_value`: where an attribute's value puts its source expression.
pub(crate) fn attr_out(value: &AttrValue) -> Out {
    match value {
        AttrValue::Source(source) => Out::source(*source),
        // A folded value replaces its expression; the plan refuses JSX in object values.
        AttrValue::Folded(..)
        | AttrValue::Text(_)
        | AttrValue::True
        | AttrValue::Object { .. }
        | AttrValue::Part { .. } => Out::none(),
        // `(() => { return value; })()`.
        AttrValue::NoInline(inner, _) => Out::Seq(vec![Out::returning(attr_out(inner))]),
    }
}

/// `spread_statement`: the props in source order.
fn spread_out(spread: &crate::SpreadCall<'_>) -> Out {
    use solid_plan::{SpreadEntry, SpreadForm, SpreadValue};
    let mut keys = spread.keys.iter();
    let mut parts = Vec::with_capacity(spread.spread.entries.len());
    for entry in &spread.spread.entries {
        parts.push(match entry {
            SpreadEntry::Source { value, form, .. } => match form {
                SpreadForm::Raw => Out::source(*value),
                SpreadForm::Thunk => Out::returning(Out::source(*value)),
                SpreadForm::Callee => Out::part(*value, vec![Step::Callee]),
                SpreadForm::Marked => Out::Seq(vec![Out::source(*value)]),
            },
            SpreadEntry::Prop { value, .. } => {
                let style = keys
                    .next()
                    .is_some_and(|key| spread.wrap_style && key == "style");
                match value {
                    SpreadValue::Bare | SpreadValue::Text(_) => Out::none(),
                    // `get style() { return (() => { return v; })(); }`.
                    SpreadValue::Expression { value, .. } if style => {
                        Out::returning(Out::Seq(vec![Out::returning(Out::source(*value))]))
                    }
                    SpreadValue::Expression {
                        value,
                        dynamic: true,
                        ..
                    } => Out::returning(Out::source(*value)),
                    SpreadValue::Expression {
                        value,
                        dynamic: false,
                        ..
                    } => Out::source(*value),
                }
            }
            SpreadEntry::Key { .. } => Out::none(),
        });
    }
    Out::Seq(parts)
}

/// `effect_statement`: the getter (the setter holds no source).
fn effect_out(effect: &EffectCall) -> Out {
    let read = |slot: &crate::EffectSlot| {
        let value = attr_out(&slot.value);
        if slot.read_shallow || slot.negate {
            Out::Seq(vec![value])
        } else {
            value
        }
    };
    match effect.slots.as_slice() {
        [slot] if !slot.read_shallow && slot.called_function => match &slot.value {
            AttrValue::Source(value) => Out::part(*value, vec![Step::Callee]),
            value @ (AttrValue::Text(_)
            | AttrValue::True
            | AttrValue::Folded(..)
            | AttrValue::Object { .. }
            | AttrValue::Part { .. }
            | AttrValue::NoInline(..)) => attr_out(value),
        },
        [slot] => Out::concise(read(slot)),
        slots => Out::returning(Out::Seq(slots.iter().map(read).collect())),
    }
}

/// `build_component`.
fn component(layout: &ComponentLayout<'_>) -> Shape {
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
    Shape {
        setup,
        value: Out::Seq(values),
    }
}

/// `build_children`.
fn children(layout: &ComponentLayout<'_>) -> Out {
    let mut nodes = layout.children.iter();
    let mut node_child = || split_node(nodes.next().expect("a layout for every node child"));
    let expression = |value: ExprRef, condition: Option<&Condition>| match condition {
        Some(condition) => inline_condition(value, &[], condition),
        None => Out::source(value),
    };
    match layout.plan.children.as_slice() {
        [] => Out::none(),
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
            ComponentChild::Node(_) => {
                let built = node_child();
                let mut statements = built.setup;
                statements.push(Stmt::Return(built.value));
                Out::Function(Body::Statements(statements))
            }
        },
        children => {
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
                        if *dynamic {
                            Out::Seq(vec![Out::returning(out)])
                        } else {
                            out
                        }
                    }
                    ComponentChild::Spread { value, dynamic, .. } => {
                        let out = Out::source(*value);
                        if *dynamic {
                            Out::Seq(vec![Out::returning(out)])
                        } else {
                            out
                        }
                    }
                    ComponentChild::Node(_) => in_place(node_child()),
                });
            }
            Out::returning(Out::Seq(elements))
        }
    }
}

/// `split_node`: a node child with its setup kept apart.
fn split_node(layout: &NodeLayout<'_>) -> Shape {
    match layout {
        NodeLayout::Fragment(layout) => fragment(layout),
        NodeLayout::Template(_)
        | NodeLayout::Component(_)
        | NodeLayout::Native(_)
        | NodeLayout::Root(_) => node(layout),
    }
}

/// `build_fragment`.
fn fragment(layout: &FragmentLayout<'_>) -> Shape {
    let mut nodes = layout.children.iter();
    let mut child = |child: &FragmentChild| -> Shape {
        match child {
            FragmentChild::Text { .. } => value(Out::none()),
            FragmentChild::Expression {
                value: source,
                hole,
                ..
            } => value(match hole {
                None => Out::source(*source),
                Some(Hole::Condition(condition)) => Out::Seq(vec![Out::returning(
                    inline_condition(*source, &[], condition),
                )]),
                Some(Hole::Callee) => Out::Seq(vec![Out::part(*source, vec![Step::Callee])]),
                Some(Hole::Thunk | Hole::Raw) => {
                    Out::Seq(vec![Out::returning(Out::source(*source))])
                }
            }),
            FragmentChild::Show { ternary, hole, .. } => value(match hole {
                None => show_parts(ternary, None),
                Some(Hole::Condition(condition)) => {
                    Out::Seq(vec![Out::returning(show_inline(ternary, condition))])
                }
                Some(Hole::Thunk | Hole::Raw | Hole::Callee) => {
                    Out::Seq(vec![Out::returning(show_parts(ternary, None))])
                }
            }),
            FragmentChild::Spread {
                value: source,
                dynamic,
                ..
            } => value(if *dynamic {
                Out::Seq(vec![Out::returning(Out::source(*source))])
            } else {
                Out::source(*source)
            }),
            FragmentChild::Node(_) => {
                split_node(nodes.next().expect("a layout for every node child"))
            }
        }
    };
    match layout.plan.children.as_slice() {
        [] => value(Out::none()),
        [only] => child(only),
        children => value(Out::Seq(
            children
                .iter()
                .map(|entry| in_place(child(entry)))
                .collect(),
        )),
    }
}
