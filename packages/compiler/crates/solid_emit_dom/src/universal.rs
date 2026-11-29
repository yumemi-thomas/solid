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
//! Implemented: native roots with static attributes (as written: every name, duplicates and the
//! removed 1.x forms kept, strings decoded, expressions folded), text nodes (merged with folded
//! expressions, named when the element has several children), nested elements, component and
//! fragment children, and holes (`insert` with its anchor, conditions memoized on the lowered
//! branches). Refused: roots holding other roots, dynamic attributes, refs, spreads, `children`
//! attributes and `<Show>` holes.

use oxc_allocator::Vec as ArenaVec;
use oxc_ast::ast::Expression;
use oxc_ast::builder::AstBuilder;
use oxc_span::Span;
use solid_plan::{AttrSlot, Element, InlineValue, Insert, PlanExpr, PlanNode, Unsupported};

use crate::build::{Built, Sources, call_named, identifier, string, var_statement};
use crate::build_component::init_property;
use crate::lower::Lowering;
use crate::{
    AttrValue, DomOptions, HoleValue, InsertCall, Marker, NodeInsert, NodeLayout, Refusal,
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
    /// The root element's `_el$`.
    pub element: String,
    /// Every node created, in legacy's order: an element's own declaration, then its children's
    /// (text nodes and nested elements) in child order.
    pub creations: Vec<Creation>,
    /// The calls that set the subtree up.
    pub calls: Vec<Call<'p>>,
}

impl NativeLayout<'_> {
    /// Whether the root needs setup statements, or is just its `createElement` call.
    pub fn has_setup(&self) -> bool {
        self.creations.len() > 1 || !self.calls.is_empty()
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

/// A property of `createElement`'s props object: an attribute as written.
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

/// One element's results, before its parent merges them.
struct Native<'p> {
    id: String,
    creations: Vec<Creation>,
    calls: Vec<Call<'p>>,
}

/// A child of a native element as legacy plans it (`ChildPlan`): text runs merged.
enum Planned<'p> {
    Text { value: String, id: Option<String> },
    Native(Native<'p>),
    Hole(InsertCall<'p>),
    Node(NodeLayout<'p>, Span),
}

impl<'p> Lowering<'_, '_, '_, '_, 'p> {
    /// Lays out a universal root.
    pub(crate) fn native_root(
        &mut self,
        element: &'p Element,
    ) -> Result<NativeLayout<'p>, Refusal> {
        let native = self.native(element)?;
        Ok(NativeLayout {
            span: element.span,
            element: native.id,
            creations: native.creations,
            calls: native.calls,
        })
    }

    /// `lower_native_element`: the element's `_el$`, its attributes in source order, then its
    /// children in order.
    fn native(&mut self, element: &'p Element) -> Result<Native<'p>, Refusal> {
        let id = self.names.fresh("_el$");
        self.request("createElement");
        if element.spread.is_some() {
            return Err(Unsupported::new(element.span, "universal spread").into());
        }
        let mut props = Vec::with_capacity(element.attrs.len());
        for slot in &element.attrs {
            props.push(self.prop(slot)?);
        }
        let mut native = Native {
            id,
            creations: vec![Creation {
                name: String::new(),
                span: element.span,
                init: Created::Element {
                    tag: element.tag.clone(),
                    props,
                },
            }],
            calls: Vec::new(),
        };
        native.creations[0].name = native.id.clone();
        self.native_children(element, &mut native)?;
        Ok(native)
    }

    /// An attribute as an init prop: its name as written, its value folded.
    fn prop(&mut self, slot: &'p AttrSlot) -> Result<Prop, Refusal> {
        let (key, span, value, text_span) = match slot {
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
                (name, *span, value, *text_span)
            }
            AttrSlot::Write {
                name,
                value,
                dynamic,
                marked,
                span,
                object,
                ..
            } => {
                if self.emitter.options.effect_wrapper.is_some() && *dynamic && !*marked {
                    return Err(Unsupported::new(*span, "universal dynamic attribute").into());
                }
                let PlanExpr::Source(source) = value else {
                    unreachable!("a write's value comes from source");
                };
                let value = match object.as_deref() {
                    Some(object) if object.folds() => AttrValue::Object {
                        source: *source,
                        keep: None,
                        folds: object
                            .properties
                            .iter()
                            .enumerate()
                            .filter_map(|(index, property)| {
                                Some((index as u32, property.fold.clone()?))
                            })
                            .collect(),
                    },
                    _ => AttrValue::Source(*source),
                };
                (name, *span, value, *span)
            }
            AttrSlot::Event {
                name,
                handler,
                span,
                dynamic,
                ..
            } => {
                if self.emitter.options.effect_wrapper.is_some() && *dynamic {
                    return Err(Unsupported::new(*span, "universal dynamic attribute").into());
                }
                let PlanExpr::Source(source) = handler.value else {
                    unreachable!("a handler comes from source");
                };
                (name, *span, AttrValue::Source(source), *span)
            }
            AttrSlot::Ref(reference) => {
                return Err(Unsupported::new(reference.span, "universal ref").into());
            }
            AttrSlot::Children(children) => {
                return Err(Unsupported::new(children.span, "universal children attribute").into());
            }
        };
        Ok(Prop {
            span,
            key: key.clone(),
            value,
            text_span,
        })
    }

    /// `lower_universal_children`: each child planned in order (text runs merged with folded
    /// expressions, nested elements laid out, components and fragments lowered whole, holes
    /// wrapped), then a name for each text run when the element has several children, then the
    /// statements with each hole's anchor.
    fn native_children(
        &mut self,
        element: &'p Element,
        native: &mut Native<'p>,
    ) -> Result<(), Refusal> {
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
                    *id = Some(self.names.fresh("_el$"));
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
        native.calls.extend(appends);
        native.calls.extend(inserts);
        Ok(())
    }

    /// A hole as `insert` receives it: as written, behind a thunk, a zero-argument call's
    /// callee, or a condition with its outermost test hoisted into a `_c$` memo (named now).
    fn hole(&mut self, insert: &'p Insert) -> Result<InsertCall<'p>, Refusal> {
        let value = match &insert.value {
            PlanExpr::Source(value) => HoleValue::Source(*value),
            PlanExpr::Show(ternary) => {
                return Err(Unsupported::new(ternary.span, "universal Show hole").into());
            }
            PlanExpr::Folded(_) | PlanExpr::Synth(_) => unreachable!("holes come from source"),
        };
        self.request("insert");
        let shape = match &insert.hole {
            solid_plan::Hole::Raw => crate::Shape::Raw,
            solid_plan::Hole::Thunk => crate::Shape::Thunk,
            solid_plan::Hole::Callee => crate::Shape::Callee,
            solid_plan::Hole::Condition(condition) => {
                self.request_memo();
                let memoized = condition.memoizes().then(|| self.names.fresh("_c$"));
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

/// Appends text to the last text run, or starts one.
fn push_text(planned: &mut Vec<Planned<'_>>, value: String) {
    if let Some(Planned::Text { value: last, .. }) = planned.last_mut() {
        last.push_str(&value);
    } else {
        planned.push(Planned::Text { value, id: None });
    }
}

/// Builds a universal root: its `createElement` call alone, or its creations and statements
/// with its `_el$` as the value.
pub(crate) fn build<'a>(
    ast: &AstBuilder<'a>,
    layout: &NativeLayout<'_>,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Built<'a> {
    let span = layout.span;
    if !layout.has_setup() {
        let value = created(ast, &layout.creations[0], sources);
        return Built::value(value, span);
    }
    let mut setup = Vec::with_capacity(layout.creations.len() + layout.calls.len());
    for declaration in &layout.creations {
        let init = created(ast, declaration, sources);
        setup.push(var_statement(
            ast,
            declaration.span,
            &declaration.name,
            init,
        ));
    }
    for statement in &layout.calls {
        setup.push(match statement {
            Call::InsertNode {
                span,
                parent,
                child,
            } => {
                let span = *span;
                let child = match child {
                    Child::Named(name) => identifier(ast, span, name),
                    Child::Text(text) => text_node(ast, span, text),
                };
                let call = call_named(
                    ast,
                    span,
                    "_$insertNode",
                    vec![identifier(ast, span, parent), child],
                );
                oxc_ast::ast::Statement::new_expression_statement(span, call, ast)
            }
            Call::Insert(insert) => crate::build::insert_statement(ast, insert, memo, sources),
            Call::InsertValue(insert) => {
                crate::build::node_insert_statement(ast, insert, memo, sources)
            }
        });
    }
    Built {
        value: identifier(ast, span, &layout.element),
        setup,
        span,
    }
}

/// A declaration's call.
fn created<'a>(
    ast: &AstBuilder<'a>,
    declaration: &Creation,
    sources: &mut Sources<'a, '_>,
) -> Expression<'a> {
    let span = declaration.span;
    match &declaration.init {
        Created::Text(text) => text_node(ast, span, text),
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
            call_named(ast, span, "_$createElement", arguments)
        }
    }
}

/// `_$createTextNode("text")`, spanned `span`.
fn text_node<'a>(ast: &AstBuilder<'a>, span: Span, text: &str) -> Expression<'a> {
    call_named(ast, span, "_$createTextNode", vec![string(ast, span, text)])
}
