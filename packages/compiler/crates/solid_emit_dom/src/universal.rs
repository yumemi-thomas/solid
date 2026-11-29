//! The universal output mode (`generate: "universal"`): each native element becomes a call of the
//! custom renderer's `createElement`, and its attributes, children and holes the renderer calls
//! that set it up (`docs/legacy-universal-inventory.md`).
//!
//! Universal shares everything but native elements with the DOM: components, fragments, holes
//! and their conditions, the traversal and the splicer are the DOM emitter's, laid out by the same
//! [`Lowering`] under the options universal output shares ([`UniversalOptions::shared`]). Only
//! the element layout is this module's. Legacy flattens a root's native subtree into three lists
//! (Babel's `transformElement` results merged into their parent's): creations, statements and
//! the dynamic attributes of the root's one effect.
//!
//! Implemented: native roots with their attributes as written (every name, duplicates and the
//! removed 1.x forms kept, strings decoded, expressions folded as Babel folds them in place),
//! the root's one effect for the dynamic ones, the ref protocol (the DOM's), spreads (Babel's
//! universal `processSpreads`: running objects with getters, `setProp` before the first spread
//! and for `prop:` attributes), text nodes (merged with folded expressions, named when the
//! element has several children), nested elements, component and fragment children, and holes
//! (`insert` with its anchor, conditions memoized on the lowered branches), and the roots nested
//! in it: lowered through the traversal's `Inline` hook where legacy lowers them in the middle of
//! their element, by the deferred walk elsewhere ([`shape`] describes where they end up).
//! Refused: `children` attributes.

use oxc_allocator::Vec as ArenaVec;
use oxc_ast::ast::{
    ArrayExpressionElement, BinaryOperator, BindingPattern, BindingProperty, Expression,
    LogicalOperator, PropertyKey, Statement,
};
use oxc_ast::builder::AstBuilder;
use oxc_span::Span;
use oxc_str::Ident;
use solid_plan::{
    AttrSlot, Condition, Element, ExprRef, Fold, InlineValue, Insert, Out, PlanExpr, PlanNode,
    RefKind, Shape, Spread, SpreadEntry, SpreadForm, SpreadValue, Step, Stmt, Unsupported,
};

use crate::attrs::numbered_id;
use crate::build::{
    Built, Sources, call_named, identifier, named_pattern, parameter, string, var_statement,
};
use crate::build_component::{getter, init_property};
use crate::lower::Lowering;
use crate::shape;
use crate::{
    AttrValue, DomOptions, HoleValue, InsertCall, Marker, NodeInsert, NodeLayout, RefCall, Refusal,
};

/// The options universal output reads.
#[derive(Clone, Copy)]
pub struct UniversalOptions<'o> {
    /// The renderer module every helper is imported from.
    pub module_name: &'o str,
    /// The effect helper (`effect` by default); `None` when `effectWrapper` is off, and then no
    /// attribute is dynamic.
    pub effect_wrapper: Option<&'o str>,
    /// The memo helper (`memo` by default); `None` when `memoWrapper` is off.
    pub memo_wrapper: Option<&'o str>,
    /// Memoize the tests of conditional holes.
    pub wrap_conditionals: bool,
}

impl<'o> UniversalOptions<'o> {
    /// The options the DOM's component, fragment and hole lowering read, as universal output
    /// has them: its module and wrappers, every DOM-only feature off (no hydration, no source
    /// names, no validation: legacy's universal transform has none of them).
    pub fn shared(&self) -> DomOptions<'o> {
        DomOptions {
            module_name: self.module_name,
            hydratable: false,
            context_to_custom_elements: false,
            omit_quotes: false,
            omit_attribute_spacing: false,
            inline_styles: true,
            omit_nested_closing_tags: false,
            omit_last_closing_tag: false,
            validate: false,
            wrap_conditionals: self.wrap_conditionals,
            effect_wrapper: self.effect_wrapper,
            dev: false,
            delegate_events: false,
            delegated_events: &[],
            memo_wrapper: self.memo_wrapper,
            binding_names: false,
            location_base: None,
            component_names: false,
        }
    }
}

/// The helpers in the order their imports print (legacy's `prepend_helpers`), the wrappers
/// imported under their configured names.
pub(crate) const HELPERS: &[&str] = &[
    "createTextNode",
    "memo",
    "effect",
    "createComponent",
    "mergeProps",
    "spread",
    "insert",
    "insertNode",
    "setProp",
    "ref",
    "applyRef",
    "createElement",
];

pub(crate) fn helper_rank(name: &str) -> u32 {
    HELPERS
        .iter()
        .position(|helper| *helper == name)
        .expect("a universal helper") as u32
}

/// What one universal root emits: its native subtree flattened, as legacy merges each element's
/// results into its parent's.
#[derive(Debug)]
pub struct NativeLayout<'p> {
    /// The root element's span.
    pub span: Span,
    /// What the renderer's helper locals end in: `2` in dynamic mode, where the DOM's take the
    /// plain names.
    pub suffix: &'static str,
    /// The root element's `_el$`.
    pub element: String,
    /// Every node created, in legacy's order: an element's own declaration, then its children's
    /// (text nodes and nested elements) in child order.
    pub creations: Vec<Creation>,
    /// The calls that set the subtree up.
    pub calls: Vec<Call<'p>>,
    /// The root's one effect, for the dynamic attributes of its whole subtree.
    pub effect: Option<Effect>,
}

impl NativeLayout<'_> {
    /// Whether the root needs setup statements, or is just its `createElement` call.
    pub fn has_setup(&self) -> bool {
        self.creations.len() > 1 || !self.calls.is_empty() || self.effect.is_some()
    }
}

/// `var <name> = ...;`, spanned `span`.
#[derive(Debug)]
pub struct Creation {
    pub name: String,
    pub span: Span,
    pub init: Created,
}

#[derive(Debug)]
pub enum Created {
    /// `_$createElement("tag"[, { props }])`.
    Element { tag: String, props: Vec<Prop> },
    /// `_$createTextNode("text")`.
    Text(String),
}

/// A property of a props object: an attribute as written.
#[derive(Debug)]
pub struct Prop {
    pub span: Span,
    pub key: String,
    pub value: AttrValue,
    /// Where a string value's literal is.
    pub text_span: Span,
}

#[derive(Debug)]
pub enum Call<'p> {
    /// `_$insertNode(parent, child)`, spanned like the parent element.
    InsertNode {
        span: Span,
        parent: String,
        child: Child,
    },
    /// The ref protocol's statements (the DOM's).
    Ref(RefCall),
    /// `_$setProp(element, "key", value)`, an attribute of an element with a spread set once.
    SetProp { element: String, prop: Prop },
    /// `_$spread(element, props, hasChildren)`.
    Spread(SpreadCall),
    /// `_$insert(parent, value[, anchor])` for a hole.
    Insert(InsertCall<'p>),
    /// `_$insert(parent, value[, anchor])` for a component or fragment child.
    InsertValue(NodeInsert<'p>),
}

/// What `insertNode` appends.
#[derive(Debug)]
pub enum Child {
    /// A node created with a name.
    Named(String),
    /// A text node created in place.
    Text(String),
}

/// `_$effect(getter, setter)`: each slot written with `_$setProp(el, "key", value, prev)` when
/// it changes.
#[derive(Debug)]
pub struct Effect {
    /// The effect helper's local (`_$effect`).
    pub local: String,
    pub slots: Vec<Slot>,
}

/// One dynamic attribute.
#[derive(Debug)]
pub struct Slot {
    pub span: Span,
    pub element: String,
    pub key: String,
    pub value: AttrValue,
    /// A zero-argument call of a function expression: a lone slot's getter is the function.
    pub called_function: bool,
}

/// The props an element with a spread passes to `spread`.
#[derive(Debug)]
pub struct SpreadCall {
    pub span: Span,
    pub element: String,
    /// One source as it is, several as an array.
    pub sources: Vec<SpreadSource>,
    /// The element has JSX children, whitespace included.
    pub has_children: bool,
}

#[derive(Debug)]
pub enum SpreadSource {
    /// A spread's value: as written, behind `() => { return value; }`, or a plain call's
    /// callee (`form`), spanned `span`.
    Value {
        value: ExprRef,
        span: Span,
        form: SpreadForm,
    },
    /// The attributes written since the previous spread, as an object spanned `span`.
    Object { span: Span, props: Vec<SpreadProp> },
}

#[derive(Debug)]
pub enum SpreadProp {
    Init(Prop),
    /// `get key() { return value; }`, a condition's tests memoized inline (spanned like the
    /// container).
    Getter {
        span: Span,
        key: String,
        value: ExprRef,
        condition: Option<(Condition, Span)>,
    },
}

/// One element's results, before its parent merges them.
struct Native<'p> {
    id: String,
    creations: Vec<Creation>,
    calls: Vec<Call<'p>>,
    /// The dynamic attributes of the element and its descendants, for the root's effect.
    slots: Vec<Slot>,
}

/// A child of a native element as legacy plans it (`ChildPlan`): text runs merged.
enum Planned<'p> {
    Text { value: String, id: Option<String> },
    Native(Native<'p>),
    Hole(InsertCall<'p>),
    Node(NodeLayout<'p>, Span),
}

/// What an attribute of an element without a spread becomes.
enum Attribute {
    Init(Prop),
    Dynamic(Slot),
    Ref(RefCall),
}

impl<'p> Lowering<'_, '_, '_, '_, '_, 'p> {
    /// Lays out a universal root.
    pub(crate) fn native_root(
        &mut self,
        element: &'p Element,
    ) -> Result<NativeLayout<'p>, Refusal> {
        let native = self.native(element)?;
        let effect = if native.slots.is_empty() {
            None
        } else {
            let wrapper = self
                .emitter
                .options
                .effect_wrapper
                .expect("dynamic slots need an effect");
            self.request_as("effect", wrapper);
            Some(Effect {
                local: format!("_${wrapper}"),
                slots: native.slots,
            })
        };
        Ok(NativeLayout {
            span: element.span,
            suffix: self.emitter.renderer_suffix(),
            element: native.id,
            creations: native.creations,
            calls: native.calls,
            effect,
        })
    }

    /// `lower_native_element`: the element's `_el$`, its attributes in source order, then its
    /// children in order. Its calls: the children's `insertNode`s, its refs (the last written
    /// first), its `setProp`s and `spread`, then the children's inserts and calls.
    fn native(&mut self, element: &'p Element) -> Result<Native<'p>, Refusal> {
        let id = self.cx.names.fresh("_el$");
        self.request("createElement");
        let mut props = Vec::new();
        let mut refs: Vec<RefCall> = Vec::new();
        let mut writes = Vec::new();
        let mut slots = Vec::new();
        match &element.spread {
            Some(spread) => {
                self.native_spread(element, spread, &id, &mut refs, &mut writes, &mut slots)?;
            }
            None => {
                for slot in &element.attrs {
                    // A `children` attribute is never a prop: the last one is the element's
                    // child when it has no JSX children (planned there).
                    if matches!(slot, AttrSlot::Children(_)) {
                        continue;
                    }
                    match self.attribute(slot, &id)? {
                        Attribute::Init(prop) => props.push(prop),
                        Attribute::Dynamic(slot) => slots.push(slot),
                        // Legacy unshifts each ref's statements.
                        Attribute::Ref(call) => refs.insert(0, call),
                    }
                }
            }
        }
        let mut native = Native {
            id: id.clone(),
            creations: vec![Creation {
                name: id,
                span: element.span,
                init: Created::Element {
                    tag: element.tag.clone(),
                    props,
                },
            }],
            calls: Vec::new(),
            slots,
        };
        let (appends, inserts) = self.native_children(element, &mut native)?;
        native.calls = appends;
        native.calls.extend(refs.into_iter().map(Call::Ref));
        native.calls.extend(writes);
        native.calls.extend(inserts);
        Ok(native)
    }

    /// An attribute: an init prop (its name as written, its value folded), a dynamic slot of
    /// the root's effect, or a ref.
    fn attribute(&mut self, slot: &'p AttrSlot, element: &str) -> Result<Attribute, Refusal> {
        let effect = self.emitter.options.effect_wrapper.is_some();
        let (key, span, value, text_span, dynamic, called_function) = match slot {
            AttrSlot::Inline {
                name,
                value,
                span,
                text_span,
                expression,
            } => {
                let value = match (value, expression) {
                    (InlineValue::Bare, _) => AttrValue::True,
                    (InlineValue::Text(text), _) => AttrValue::Text(text.clone()),
                    // A literal as written stays as it is.
                    (InlineValue::Folded(_), Some((source, true))) => AttrValue::Source(*source),
                    (InlineValue::Folded(folded), Some((source, false))) => {
                        AttrValue::Folded(folded.clone(), *source)
                    }
                    (InlineValue::Folded(_), None) => unreachable!("folded from an expression"),
                };
                (name, *span, value, *text_span, false, false)
            }
            AttrSlot::Write {
                name,
                value,
                dynamic,
                marked,
                span,
                object,
                called_function,
                ..
            } => {
                let PlanExpr::Source(source) = value else {
                    unreachable!("a write's value comes from source");
                };
                let fold = object.as_deref().and_then(|object| {
                    object.folds().then(|| {
                        Fold::Object(
                            object
                                .properties
                                .iter()
                                .enumerate()
                                .filter_map(|(index, property)| {
                                    Some((index as u32, property.fold.clone()?))
                                })
                                .collect(),
                        )
                    })
                });
                let value = folded_value(*source, fold.as_ref());
                let dynamic = *dynamic && !*marked;
                if !(effect && dynamic) {
                    self.walk_inline(*source)?;
                }
                (name, *span, value, *span, dynamic, *called_function)
            }
            AttrSlot::Event {
                name,
                handler,
                span,
                dynamic,
                ..
            } => {
                let PlanExpr::Source(source) = handler.value else {
                    unreachable!("a handler comes from source");
                };
                if !(effect && *dynamic) {
                    self.walk_inline(source)?;
                }
                let value = AttrValue::Source(source);
                (name, *span, value, *span, *dynamic, handler.called_function)
            }
            AttrSlot::Ref(reference) => {
                let PlanExpr::Source(value) = reference.value else {
                    unreachable!("a ref comes from source");
                };
                self.walk_inline(value)?;
                self.request("ref");
                let ref_id =
                    (reference.kind != RefKind::Callable).then(|| self.cx.names.fresh("_ref$"));
                return Ok(Attribute::Ref(RefCall {
                    span: reference.span,
                    element: element.to_owned(),
                    value,
                    kind: reference.kind,
                    ref_id,
                }));
            }
            AttrSlot::Children(_) => unreachable!("never a prop"),
        };
        if effect && dynamic {
            self.request("setProp");
            return Ok(Attribute::Dynamic(Slot {
                span,
                element: element.to_owned(),
                key: key.clone(),
                value,
                called_function,
            }));
        }
        Ok(Attribute::Init(Prop {
            span,
            key: key.clone(),
            value,
            text_span,
        }))
    }

    /// `process_universal_spreads`: the spreads and the attributes after the first in running
    /// objects, every dynamic attribute a getter; a static attribute before the first spread,
    /// and any `prop:` attribute, set on its own (`setProp`, or the effect when dynamic).
    fn native_spread(
        &mut self,
        element: &'p Element,
        spread: &'p Spread,
        id: &str,
        refs: &mut Vec<RefCall>,
        writes: &mut Vec<Call<'p>>,
        slots: &mut Vec<Slot>,
    ) -> Result<(), Refusal> {
        let effect = self.emitter.options.effect_wrapper.is_some();
        let mut sources = Vec::new();
        let mut running = Vec::new();
        let mut first = false;
        // Only refs stay attributes beside a spread; they take their place in source order.
        let mut attrs = element
            .attrs
            .iter()
            .filter_map(|slot| match slot {
                AttrSlot::Ref(reference) => Some((reference.span.start, slot)),
                AttrSlot::Inline { .. }
                | AttrSlot::Write { .. }
                | AttrSlot::Children(_)
                | AttrSlot::Event { .. } => None,
            })
            .peekable();
        for entry in &spread.entries {
            let start = match entry {
                SpreadEntry::Source { span, .. }
                | SpreadEntry::Prop { span, .. }
                | SpreadEntry::Key { span, .. } => span.start,
            };
            while let Some((_, slot)) = attrs.next_if(|(at, _)| *at < start) {
                if let Attribute::Ref(call) = self.attribute(slot, id)? {
                    refs.insert(0, call);
                }
            }
            let (key, span, value, text_span) = match entry {
                SpreadEntry::Source {
                    value,
                    span,
                    dynamic,
                    plain_call,
                    ..
                } => {
                    first = true;
                    if !running.is_empty() {
                        sources.push(SpreadSource::Object {
                            span: *span,
                            props: std::mem::take(&mut running),
                        });
                    }
                    // The static marker does not count here.
                    let form = match (*dynamic, *plain_call) {
                        (false, _) => SpreadForm::Raw,
                        (true, true) => SpreadForm::Callee,
                        (true, false) => SpreadForm::Thunk,
                    };
                    sources.push(SpreadSource::Value {
                        value: *value,
                        span: *span,
                        form,
                    });
                    continue;
                }
                SpreadEntry::Prop {
                    name,
                    span,
                    value,
                    text_span,
                } => (name.as_str(), *span, value, *text_span),
                SpreadEntry::Key {
                    span,
                    value,
                    text_span,
                } => ("$key", *span, value, *text_span),
            };
            let source = match value {
                SpreadValue::Expression { value, .. } => Some(*value),
                SpreadValue::Bare | SpreadValue::Text(_) => None,
            };
            let (value, dynamic) = match value {
                SpreadValue::Bare => (AttrValue::True, None),
                SpreadValue::Text(text) => (AttrValue::Text(text.clone()), None),
                SpreadValue::Expression {
                    value,
                    dynamic,
                    container,
                    fold,
                    condition,
                    called_function,
                    ..
                } => (
                    folded_value(*value, fold.as_ref()),
                    dynamic.then_some((*value, condition.as_ref(), *container, *called_function)),
                ),
            };
            // A `ref` (one written without an expression is a prop here) and `prop:` keep the
            // attribute path.
            let attribute_path = key == "ref" || key.starts_with("prop:");
            if (first || dynamic.is_some()) && !attribute_path {
                running.push(match dynamic {
                    Some((value, condition, container, _)) => {
                        if condition.is_some() {
                            self.request_memo();
                        }
                        SpreadProp::Getter {
                            span,
                            key: key.to_owned(),
                            value,
                            condition: condition.map(|condition| (condition.clone(), container)),
                        }
                    }
                    None => SpreadProp::Init(Prop {
                        span,
                        key: key.to_owned(),
                        value,
                        text_span,
                    }),
                });
                continue;
            }
            // Static before the first spread: never a prop (the plan makes it the element's
            // child when it has no JSX children).
            if key == "children" {
                continue;
            }
            self.request("setProp");
            if let (true, Some((.., called_function))) = (effect, dynamic) {
                slots.push(Slot {
                    span,
                    element: id.to_owned(),
                    key: key.to_owned(),
                    value,
                    called_function,
                });
            } else {
                // Legacy walks the value as it folded it: a literal holds no root.
                if let Some(source) = source
                    && !matches!(value, AttrValue::Folded(..))
                {
                    self.walk_inline(source)?;
                }
                writes.push(Call::SetProp {
                    element: id.to_owned(),
                    prop: Prop {
                        span,
                        key: key.to_owned(),
                        value,
                        text_span,
                    },
                });
            }
        }
        for (_, slot) in attrs {
            if let Attribute::Ref(call) = self.attribute(slot, id)? {
                refs.insert(0, call);
            }
        }
        if !running.is_empty() {
            sources.push(SpreadSource::Object {
                span: element.span,
                props: running,
            });
        }
        self.request("spread");
        writes.push(Call::Spread(SpreadCall {
            span: element.span,
            element: id.to_owned(),
            sources,
            // Whitespace included, a `children` attribute not.
            has_children: element.flags.has_jsx_children
                && element.children_source == solid_plan::ChildrenSource::Jsx,
        }));
        Ok(())
    }

    /// `lower_universal_children`: each child planned in order (text runs merged with folded
    /// expressions, nested elements laid out, components and fragments lowered whole, holes
    /// wrapped), then a name for each text run when the element has several children, then the
    /// statements with each hole's anchor.
    fn native_children(
        &mut self,
        element: &'p Element,
        native: &mut Native<'p>,
    ) -> Result<(Vec<Call<'p>>, Vec<Call<'p>>), Refusal> {
        let mut planned: Vec<Planned<'p>> = Vec::with_capacity(element.children.len());
        for child in &element.children {
            match child {
                PlanNode::Text { value, .. } => {
                    push_text(&mut planned, solid_plan::text::decode_html_entities(value));
                }
                PlanNode::Insert(insert) if !insert.spread && insert.folded.is_some() => {
                    let text = insert.folded.clone().expect("folded").into_text();
                    push_text(&mut planned, text);
                }
                PlanNode::Insert(insert) => planned.push(Planned::Hole(self.hole(insert)?)),
                PlanNode::Element(child) if !child.universal => {
                    return Err(crate::lower::nesting_error(child, element, 8));
                }
                PlanNode::Element(child) => planned.push(Planned::Native(self.native(child)?)),
                PlanNode::Component(component) => {
                    let layout = self.component(component)?;
                    self.request("insert");
                    planned.push(Planned::Node(
                        NodeLayout::Component(Box::new(layout)),
                        component.span,
                    ));
                }
                PlanNode::Fragment(fragment) => {
                    let layout = self.fragment(fragment)?;
                    self.request("insert");
                    planned.push(Planned::Node(NodeLayout::Fragment(layout), fragment.span));
                }
                PlanNode::Foreign(_) => {
                    return Err(Unsupported::new(element.span, "foreign child").into());
                }
            }
        }
        // Babel's `checkLength`, counted before the text runs merged.
        let several = element.children.len() > 1;
        if several {
            for plan in &mut planned {
                if let Planned::Text { id, .. } = plan {
                    *id = Some(self.cx.names.fresh("_el$"));
                }
            }
        }
        // An insert's anchor: the next text or element child's node, else `null`.
        let anchors: Vec<Option<Marker>> = (0..planned.len())
            .map(|index| {
                several.then(|| {
                    planned[index + 1..]
                        .iter()
                        .find_map(|plan| match plan {
                            Planned::Text { id, .. } => id.clone(),
                            Planned::Native(native) => Some(native.id.clone()),
                            Planned::Hole(_) | Planned::Node(..) => None,
                        })
                        .map_or(Marker::Null, Marker::Node)
                })
            })
            .collect();
        let span = element.span;
        let mut appends = Vec::new();
        let mut inserts = Vec::new();
        for (plan, anchor) in planned.into_iter().zip(anchors) {
            match plan {
                Planned::Text { value, id } => {
                    self.request("createTextNode");
                    self.request("insertNode");
                    let child = match id {
                        Some(id) => {
                            native.creations.push(Creation {
                                name: id.clone(),
                                span,
                                init: Created::Text(value),
                            });
                            Child::Named(id)
                        }
                        None => Child::Text(value),
                    };
                    appends.push(Call::InsertNode {
                        span,
                        parent: native.id.clone(),
                        child,
                    });
                }
                Planned::Native(child) => {
                    self.request("insertNode");
                    native.creations.extend(child.creations);
                    native.slots.extend(child.slots);
                    appends.push(Call::InsertNode {
                        span,
                        parent: native.id.clone(),
                        child: Child::Named(child.id),
                    });
                    inserts.extend(child.calls);
                }
                Planned::Hole(mut insert) => {
                    insert.parent = native.id.clone();
                    insert.marker = anchor;
                    inserts.push(Call::Insert(insert));
                }
                Planned::Node(node, span) => inserts.push(Call::InsertValue(NodeInsert {
                    span,
                    parent: native.id.clone(),
                    node,
                    marker: anchor,
                })),
            }
        }
        Ok((appends, inserts))
    }

    /// A hole as `insert` receives it: as written, behind a thunk, a zero-argument call's
    /// callee, or a condition with its outermost test hoisted into a `_c$` memo (named now).
    fn hole(&mut self, insert: &'p Insert) -> Result<InsertCall<'p>, Refusal> {
        // Legacy lowers the roots in a hole before it wraps it: a lowered `<Show>`'s ternary
        // in order, its consequent a root of its own.
        let value = match &insert.value {
            PlanExpr::Source(value) => {
                self.walk_inline(*value)?;
                HoleValue::Source(*value)
            }
            PlanExpr::Show(ternary) => {
                self.walk_inline(ternary.when)?;
                if let Some(body) = ternary.body {
                    self.lower_inline(body)?;
                }
                if let Some(fallback) = ternary.fallback {
                    self.walk_inline(fallback)?;
                }
                HoleValue::Show(ternary)
            }
            PlanExpr::Folded(_) | PlanExpr::Synth(_) => unreachable!("holes come from source"),
        };
        self.request("insert");
        let shape = match &insert.hole {
            solid_plan::Hole::Raw => crate::Shape::Raw,
            // Legacy wraps the hole's value as it lowered it.
            solid_plan::Hole::Thunk if self.lowered_callee(&insert.value) => {
                crate::Shape::LoweredCallee
            }
            solid_plan::Hole::Thunk => crate::Shape::Thunk,
            solid_plan::Hole::Callee => crate::Shape::Callee,
            solid_plan::Hole::Condition(condition) => {
                self.request_memo();
                let memoized = condition.memoizes().then(|| self.cx.names.fresh("_c$"));
                crate::Shape::Condition {
                    condition: condition.clone(),
                    memoized,
                }
            }
        };
        Ok(InsertCall {
            span: insert.span,
            parent: String::new(),
            value,
            value_span: insert.span,
            shape,
            scope: None,
            marker: None,
            label: None,
        })
    }
}

impl Lowering<'_, '_, '_, '_, '_, '_> {
    /// Whether a hole's value is a root lowered (inline, just now) to a zero-argument call: an
    /// arrow called in place around its setup.
    fn lowered_callee(&self, value: &PlanExpr) -> bool {
        let PlanExpr::Source(value) = value else {
            return false;
        };
        self.cx
            .layout
            .roots
            .get(&solid_plan::RootKey::Jsx(value.0))
            .is_some_and(lowered_call)
    }

    /// The transform walk over `value` (one of the root's expressions) now: legacy lowers the
    /// roots in a static attribute's value, a ref, a hole and a spread child while it lowers
    /// their element.
    fn walk_inline(&mut self, value: ExprRef) -> Result<(), Refusal> {
        if self.cx.recorded.is_some() {
            return Ok(());
        }
        let walked = match self.inline.as_deref_mut() {
            Some(inline) => inline.walk(self.cx, value, &[]),
            None => Ok(()),
        };
        self.record(walked)
    }

    /// Lowers `key`, a root no source node holds (a `<Show>`'s consequent), now.
    fn lower_inline(&mut self, key: solid_plan::RootKey) -> Result<(), Refusal> {
        if self.cx.recorded.is_some() {
            return Ok(());
        }
        let lowered = match self.inline.as_deref_mut() {
            Some(inline) => inline.root(self.cx, key),
            None => Ok(()),
        };
        self.record(lowered)
    }

    /// An inline walk's compile error is recorded, and the root's layout goes on (legacy's
    /// visit records it and returns); a refusal stops it.
    fn record(&mut self, walked: Result<(), Refusal>) -> Result<(), Refusal> {
        match walked {
            Err(Refusal::Error(error)) => {
                self.cx.recorded = Some(error);
                Ok(())
            }
            walked => walked,
        }
    }
}

/// Whether a root lowered in place is a zero-argument call: an arrow called at once around its
/// setup (a fragment is its one child's value).
fn lowered_call(layout: &NodeLayout<'_>) -> bool {
    match layout {
        NodeLayout::Fragment(fragment) => match (
            fragment.plan.children.as_slice(),
            fragment.children.as_slice(),
        ) {
            ([solid_plan::FragmentChild::Node(_)], [child]) => lowered_call(child),
            _ => false,
        },
        NodeLayout::Template(_)
        | NodeLayout::Native(_)
        | NodeLayout::Component(_)
        | NodeLayout::Root(_) => shape::has_setup(layout),
    }
}

/// A value as Babel's in-place folding leaves it: the literal it folds to, the object with its
/// folded properties, or the expression as written.
fn folded_value(source: ExprRef, fold: Option<&Fold>) -> AttrValue {
    match fold {
        Some(Fold::Literal(literal)) => AttrValue::Folded(literal.clone(), source),
        Some(Fold::Object(folds)) => AttrValue::Object {
            source,
            keep: None,
            folds: folds.clone(),
        },
        None => AttrValue::Source(source),
    }
}

/// Appends text to the last text run, or starts one.
fn push_text(planned: &mut Vec<Planned<'_>>, value: String) {
    if let Some(Planned::Text { value: last, .. }) = planned.last_mut() {
        last.push_str(&value);
    } else {
        planned.push(Planned::Text { value, id: None });
    }
}

/// What a universal root's output looks like to legacy's walks ([`crate::shape`]): where
/// [`build`] puts each source expression.
pub(crate) fn shape(layout: &NativeLayout<'_>) -> Shape {
    if !layout.has_setup() {
        return shape::value(created_out(&layout.creations[0]));
    }
    let mut setup = Vec::with_capacity(layout.creations.len() + layout.calls.len() + 1);
    setup.extend(
        layout
            .creations
            .iter()
            .map(|creation| Stmt::Var(created_out(creation))),
    );
    for call in &layout.calls {
        setup.push(match call {
            Call::InsertNode { .. } => Stmt::Expression(Out::none()),
            Call::Ref(reference) => shape::ref_statement(reference),
            Call::SetProp { prop, .. } => Stmt::Expression(shape::attr_out(&prop.value)),
            Call::Spread(spread) => Stmt::Expression(spread_out(spread)),
            Call::Insert(insert) => Stmt::Expression(shape::scoped(insert)),
            Call::InsertValue(insert) => {
                Stmt::Expression(shape::in_place(shape::node(&insert.node)))
            }
        });
    }
    if let Some(effect) = &layout.effect {
        setup.push(Stmt::Expression(effect_out(effect)));
    }
    Shape {
        setup,
        value: Out::none(),
    }
}

/// `created`: an element's props in order.
fn created_out(creation: &Creation) -> Out {
    match &creation.init {
        Created::Text(_) => Out::none(),
        Created::Element { props, .. } => Out::Seq(
            props
                .iter()
                .map(|prop| shape::attr_out(&prop.value))
                .collect(),
        ),
    }
}

/// `spread_statement`: the sources in order, the running objects' getters functions.
fn spread_out(spread: &SpreadCall) -> Out {
    let source = |source: &SpreadSource| match source {
        SpreadSource::Value { value, form, .. } => match form {
            SpreadForm::Raw | SpreadForm::Marked => Out::source(*value),
            SpreadForm::Thunk => Out::returning(Out::source(*value)),
            SpreadForm::Callee => Out::part(*value, vec![Step::Callee]),
        },
        SpreadSource::Object { props, .. } => Out::Seq(
            props
                .iter()
                .map(|prop| match prop {
                    SpreadProp::Init(prop) => shape::attr_out(&prop.value),
                    SpreadProp::Getter {
                        value, condition, ..
                    } => Out::returning(match condition {
                        Some((condition, _)) => shape::inline_condition(*value, &[], condition),
                        None => Out::source(*value),
                    }),
                })
                .collect(),
        ),
    };
    Out::Seq(spread.sources.iter().map(source).collect())
}

/// `effect_statement`: the getter (the setter holds no source).
fn effect_out(effect: &Effect) -> Out {
    match effect.slots.as_slice() {
        [slot] => match &slot.value {
            AttrValue::Source(value) if slot.called_function => {
                Out::part(*value, vec![Step::Callee])
            }
            value @ (AttrValue::Source(_)
            | AttrValue::Text(_)
            | AttrValue::True
            | AttrValue::Folded(..)
            | AttrValue::Object { .. }
            | AttrValue::Part { .. }
            | AttrValue::NoInline(..)) => Out::concise(shape::attr_out(value)),
        },
        slots => Out::returning(Out::Seq(
            slots
                .iter()
                .map(|slot| shape::attr_out(&slot.value))
                .collect(),
        )),
    }
}

/// Builds a universal root: its `createElement` call alone, or its creations and calls with
/// its `_el$` as the value.
pub(crate) fn build<'a>(
    ast: &AstBuilder<'a>,
    layout: &NativeLayout<'_>,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Built<'a> {
    let span = layout.span;
    let suffix = layout.suffix;
    if !layout.has_setup() {
        let value = created(ast, &layout.creations[0], suffix, sources);
        return Built::value(value, span);
    }
    let mut setup = Vec::with_capacity(layout.creations.len() + layout.calls.len() + 1);
    for creation in &layout.creations {
        let init = created(ast, creation, suffix, sources);
        setup.push(var_statement(ast, creation.span, &creation.name, init));
    }
    for call in &layout.calls {
        let statement =
            |span, expression| Statement::new_expression_statement(span, expression, ast);
        match call {
            Call::InsertNode {
                span,
                parent,
                child,
            } => {
                let span = *span;
                let child = match child {
                    Child::Named(name) => identifier(ast, span, name),
                    Child::Text(text) => text_node(ast, span, text, suffix),
                };
                let arguments = vec![identifier(ast, span, parent), child];
                let local = format!("_$insertNode{suffix}");
                setup.push(statement(span, call_named(ast, span, &local, arguments)));
            }
            Call::Ref(reference) => setup.extend(crate::build::ref_statements(
                ast, reference, suffix, sources,
            )),
            Call::SetProp { element, prop } => {
                let value = prop_value(ast, prop, sources);
                let call = set_prop(ast, prop.span, element, &prop.key, value, None, suffix);
                setup.push(statement(prop.span, call));
            }
            Call::Spread(spread) => {
                setup.push(spread_statement(ast, spread, memo, suffix, sources));
            }
            Call::Insert(insert) => setup.push(crate::build::insert_statement(
                ast, insert, memo, suffix, sources,
            )),
            Call::InsertValue(insert) => setup.push(crate::build::node_insert_statement(
                ast, insert, memo, suffix, sources,
            )),
        }
    }
    if let Some(effect) = &layout.effect {
        setup.push(effect_statement(ast, effect, suffix, sources));
    }
    Built {
        value: identifier(ast, span, &layout.element),
        setup,
        span,
    }
}

/// A prop's value: a string spanned like its literal, `true` like the attribute.
fn prop_value<'a>(
    ast: &AstBuilder<'a>,
    prop: &Prop,
    sources: &mut Sources<'a, '_>,
) -> Expression<'a> {
    let span = if matches!(prop.value, AttrValue::Text(_)) {
        prop.text_span
    } else {
        prop.span
    };
    crate::build::attr_value(ast, span, &prop.value, sources)
}

/// `_$setProp(element, "key", value[, prev])`, spanned `span`.
fn set_prop<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    element: &str,
    key: &str,
    value: Expression<'a>,
    previous: Option<Expression<'a>>,
    suffix: &str,
) -> Expression<'a> {
    let mut arguments = vec![
        identifier(ast, span, element),
        string(ast, span, key),
        value,
    ];
    arguments.extend(previous);
    call_named(ast, span, &format!("_$setProp{suffix}"), arguments)
}

/// `_$spread(element, props, hasChildren)`: one source as it is, several as an array.
fn spread_statement<'a>(
    ast: &AstBuilder<'a>,
    spread: &SpreadCall,
    memo: Option<&str>,
    suffix: &str,
    sources: &mut Sources<'a, '_>,
) -> Statement<'a> {
    let span = spread.span;
    let mut values: Vec<Expression<'a>> = Vec::with_capacity(spread.sources.len());
    for source in &spread.sources {
        values.push(match source {
            SpreadSource::Value { value, span, form } => {
                let value = sources.take(*value);
                match form {
                    SpreadForm::Raw | SpreadForm::Marked => value,
                    SpreadForm::Thunk => crate::build::thunk(ast, *span, value),
                    SpreadForm::Callee => {
                        let Expression::CallExpression(call) = value else {
                            unreachable!("a callee spread is a call");
                        };
                        call.unbox().callee
                    }
                }
            }
            SpreadSource::Object { span, props } => {
                let mut properties = ArenaVec::with_capacity_in(props.len(), ast);
                for prop in props {
                    properties.push(match prop {
                        SpreadProp::Init(prop) => {
                            let value = prop_value(ast, prop, sources);
                            init_property(ast, prop.span, &prop.key, value)
                        }
                        SpreadProp::Getter {
                            span,
                            key,
                            value,
                            condition,
                        } => match condition {
                            Some((condition, container)) => {
                                let value = sources.take(*value);
                                let value = crate::build::condition_value(
                                    ast, *container, value, condition, None, memo, &mut None,
                                );
                                getter(ast, *span, key, Vec::new(), value)
                            }
                            // A root returned there is lowered with its setup in the getter.
                            None => {
                                let (setup, value) = sources.take_returned(*value);
                                getter(ast, *span, key, setup, value)
                            }
                        },
                    });
                }
                Expression::new_object_expression(*span, properties, ast)
            }
        });
    }
    let props = if values.len() == 1 {
        values.pop().expect("one source")
    } else {
        let mut elements = ArenaVec::with_capacity_in(values.len(), ast);
        elements.extend(values.into_iter().map(ArrayExpressionElement::from));
        Expression::new_array_expression(span, elements, ast)
    };
    let has_children = Expression::new_boolean_literal(span, spread.has_children, ast);
    let arguments = vec![identifier(ast, span, &spread.element), props, has_children];
    let call = call_named(ast, span, &format!("_$spread{suffix}"), arguments);
    Statement::new_expression_statement(span, call, ast)
}

/// `wrap_dynamics`: one slot as `_$effect(() => v, (_v$, _$p) => { _$setProp(el, "k", _v$,
/// _$p); })` (a called function's own function as the getter), several as
/// `_$effect(() => { return { e: v1, t: v2 }; }, ({ e, t }, _p$) => { e !== _p$?.e &&
/// _$setProp(el, "k", e, _p$?.e); … })`, spanned like the first slot.
fn effect_statement<'a>(
    ast: &AstBuilder<'a>,
    effect: &Effect,
    suffix: &str,
    sources: &mut Sources<'a, '_>,
) -> Statement<'a> {
    let (span, getter, setter) = if let [slot] = effect.slots.as_slice() {
        let span = slot.span;
        let value = crate::build::attr_value(ast, span, &slot.value, sources);
        let getter = crate::build::wrap_for_effect(ast, span, value, slot.called_function);
        let write = set_prop(
            ast,
            span,
            &slot.element,
            &slot.key,
            identifier(ast, span, "_v$"),
            Some(identifier(ast, span, "_$p")),
            suffix,
        );
        let params = vec![
            parameter(ast, span, named_pattern(ast, span, "_v$")),
            parameter(ast, span, named_pattern(ast, span, "_$p")),
        ];
        let body = vec![Statement::new_expression_statement(span, write, ast)];
        (
            span,
            getter,
            crate::build::arrow_with(ast, span, params, body),
        )
    } else {
        let span = effect.slots[0].span;
        let mut values = ArenaVec::with_capacity_in(effect.slots.len(), ast);
        let mut statements = Vec::with_capacity(effect.slots.len());
        let mut names = Vec::with_capacity(effect.slots.len());
        for (index, slot) in effect.slots.iter().enumerate() {
            let name = numbered_id(index);
            let slot_span = slot.span;
            let value = crate::build::attr_value(ast, slot_span, &slot.value, sources);
            values.push(init_property(ast, slot_span, &name, value));
            let changed = Expression::new_binary_expression(
                slot_span,
                identifier(ast, slot_span, &name),
                BinaryOperator::StrictInequality,
                crate::build::previous(ast, slot_span, &name),
                ast,
            );
            let write = set_prop(
                ast,
                slot_span,
                &slot.element,
                &slot.key,
                identifier(ast, slot_span, &name),
                Some(crate::build::previous(ast, slot_span, &name)),
                suffix,
            );
            let guarded = Expression::new_logical_expression(
                slot_span,
                changed,
                LogicalOperator::And,
                write,
                ast,
            );
            statements.push(Statement::new_expression_statement(slot_span, guarded, ast));
            names.push(name);
        }
        let object = Expression::new_object_expression(span, values, ast);
        let getter = crate::build::thunk(ast, span, object);
        let mut keys = ArenaVec::with_capacity_in(names.len(), ast);
        keys.extend(names.iter().map(|name| {
            BindingProperty::new(
                span,
                PropertyKey::new_static_identifier(span, Ident::from_str_in(name, ast), ast),
                named_pattern(ast, span, name),
                true,
                ast,
            )
        }));
        let pattern = BindingPattern::new_object_pattern(span, keys, None, ast);
        let params = vec![
            parameter(ast, span, pattern),
            parameter(ast, span, named_pattern(ast, span, "_p$")),
        ];
        (
            span,
            getter,
            crate::build::arrow_with(ast, span, params, statements),
        )
    };
    let call = call_named(ast, span, &effect.local, vec![getter, setter]);
    Statement::new_expression_statement(span, call, ast)
}

/// A declaration's call.
fn created<'a>(
    ast: &AstBuilder<'a>,
    declaration: &Creation,
    suffix: &str,
    sources: &mut Sources<'a, '_>,
) -> Expression<'a> {
    let span = declaration.span;
    match &declaration.init {
        Created::Text(text) => text_node(ast, span, text, suffix),
        Created::Element { tag, props } => {
            let mut arguments = vec![string(ast, span, tag)];
            if !props.is_empty() {
                let mut properties = ArenaVec::with_capacity_in(props.len(), ast);
                for prop in props {
                    // A string is spanned like its literal, `true` like the attribute.
                    let value_span = if matches!(prop.value, AttrValue::Text(_)) {
                        prop.text_span
                    } else {
                        prop.span
                    };
                    let value = crate::build::attr_value(ast, value_span, &prop.value, sources);
                    properties.push(init_property(ast, prop.span, &prop.key, value));
                }
                arguments.push(Expression::new_object_expression(span, properties, ast));
            }
            call_named(ast, span, &format!("_$createElement{suffix}"), arguments)
        }
    }
}

/// `_$createTextNode("text")`, spanned `span`.
fn text_node<'a>(ast: &AstBuilder<'a>, span: Span, text: &str, suffix: &str) -> Expression<'a> {
    let local = format!("_$createTextNode{suffix}");
    call_named(ast, span, &local, vec![string(ast, span, text)])
}
