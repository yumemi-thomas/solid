//! The DOM output mode: each native root becomes a cloned `template()` and the code that sets
//! it up.
//!
//! Emission has two steps, so nothing changes the tree before every root is known to be
//! supported:
//!
//! 1. [`DomEmitter::layout`] decides each root's output in emit order: its template HTML (the
//!    templates registered and deduplicated as they are met), its `_el$`/`_c$` names, the
//!    positional walks and operations of its setup, and the helpers it imports, with one shared
//!    [`Names`] and [`Imports`]. It answers [`Refusal::Unsupported`] for anything outside the
//!    implemented subset, and [`Refusal::Error`] for a template a browser would parse
//!    differently (`validate`).
//! 2. [`build`] turns a layout into nodes for the `jsx` pass to splice, moving the hole
//!    expressions out of the root's JSX.
//!
//! Implemented: native roots with static attributes, every site a root can sit in,
//! closing-tag omission, the SVG/MathML wrapper and `importNode` flags, the creation-time
//! custom-element owner and element claim of a root, and dynamic children: `insert` with its
//! markers (a following node's walk, a dedicated or shared `<!>`, `null`), positional walks and
//! their pruning, conditional holes (`wrapConditionals`, hoisted `_c$` memos), spread children
//! and `sourceNames.bindings` labels. Component calls (built-in aliases, props in source order
//! with getters, inline conditions, inlined calls, spreads and `mergeProps`, refs, children as a
//! getter or an array, `sourceNames.components` labels) and fragments are laid out as a tree
//! ([`NodeLayout`]): a component's element children are template roots of their own, laid out
//! (and their templates registered) where legacy lowers them, between the parent's names.
//! Hydratable output adopts each root from the server-rendered DOM instead of cloning it
//! (`getNextElement`, hole marker pairs, owner scopes, replayed events).

#![deny(clippy::wildcard_enum_match_arm)]

use oxc_span::Span;
use rustc_hash::FxHashMap;
use solid_kernel::{Diagnostic, Imports, Names};
use solid_plan::{Component, Condition, ExprRef, Fragment, Lower, Plans, RootKey, Unsupported};

mod attrs;
pub mod build;
mod build_component;
mod component;
mod html;
mod lower;
mod shape;
pub mod universal;

pub use build::{
    Built, Nested, Sources, build_delegate_events, build_node, build_prelude, const_this, iife,
    return_body,
};
use lower::Lowering;
pub use universal::{NativeLayout, UniversalOptions};

pub struct DomOptions<'o> {
    pub module_name: &'o str,
    pub hydratable: bool,
    pub context_to_custom_elements: bool,
    pub omit_quotes: bool,
    pub omit_attribute_spacing: bool,
    pub inline_styles: bool,
    pub omit_nested_closing_tags: bool,
    pub omit_last_closing_tag: bool,
    pub validate: bool,
    /// Memoize the tests of conditional holes.
    pub wrap_conditionals: bool,
    /// The effect helper (`effect` by default); `None` when `effectWrapper` is off, and then no
    /// attribute is bound.
    pub effect_wrapper: Option<&'o str>,
    /// Dev output: `strictHandler` around handler expressions, `setStatefulProperty`.
    pub dev: bool,
    pub delegate_events: bool,
    /// Events delegated beyond the built-in list.
    pub delegated_events: &'o [String],
    /// The memo helper (`memo` by default); `None` when `memoWrapper` is off.
    pub memo_wrapper: Option<&'o str>,
    /// `sourceNames.bindings`: name each compiled binding.
    pub binding_names: bool,
    /// `sourceNames.locations`: the root-relative path each binding's `loc` starts with.
    pub location_base: Option<&'o str>,
    /// `sourceNames.components`: name each component call.
    pub component_names: bool,
}

/// Why the DOM emitter does not produce output for a module.
#[derive(Debug)]
pub enum Refusal {
    Unsupported(Unsupported),
    /// The compile error legacy reports.
    Error(Diagnostic),
}

impl From<Unsupported> for Refusal {
    fn from(unsupported: Unsupported) -> Self {
        Refusal::Unsupported(unsupported)
    }
}

/// The helpers in the order their imports print, fixed by the transform rather than by use.
const HELPERS: &[&str] = &[
    "template",
    "getNextElement",
    "getNextMarker",
    "getNextMatch",
    "getFirstChild",
    "getNextSibling",
    "getOwner",
    "insert",
    "scope",
    "memo",
    "createComponent",
    "spread",
    "mergeProps",
    "applyRef",
    "ref",
    "style",
    "setStyleProperty",
    "readShallow",
    "className",
    "effect",
    "setAttribute",
    "setAttributeNS",
    "claimElement",
    "setProperty",
    "setStatefulProperty",
    "heldRead",
    "addEvent",
    "strictHandler",
    "delegateEvents",
    "runHydrationEvents",
];

fn helper_rank(name: &str) -> u32 {
    HELPERS
        .iter()
        .position(|helper| *helper == name)
        .expect("a known helper") as u32
}

/// A registered template.
#[derive(Debug)]
pub struct Template {
    pub name: String,
    pub html: String,
    /// The same markup without attributes and with every non-void tag closed: what `validate`
    /// checks.
    pub closed: String,
    /// `template()`'s second argument: 1 clones with `importNode`, 2 parses an SVG/MathML
    /// fragment.
    pub flag: Option<u8>,
    /// The first registration's root, for the error location.
    pub span: Span,
}

/// `var <name> = <init>;` in a root's setup.
#[derive(Debug)]
pub struct Declaration {
    pub name: String,
    pub span: Span,
    pub init: DeclarationInit,
}

#[derive(Debug)]
pub enum DeclarationInit {
    /// A positional walk to a node of the template.
    Walk(Walk),
    /// `_$getOwner()`: the creation-time owner the effect's claims run under.
    Owner,
    /// Hydratable output: `var [<name>, current] = _$getNextMarker(start.nextSibling)`, the end
    /// of the `<!$>`…`<!/>` pair whose start is `start`, and the nodes the server rendered
    /// between them.
    NextMarker { start: String, current: String },
    /// Hydratable output: `_$getNextMatch(<walk>, "tag")`, a child of `<html>` found by its tag.
    NextMatch { walk: Walk, tag: String },
}

/// `<base>.firstChild.nextSibling...` (or `<base>.nextSibling...` from an earlier walk).
#[derive(Debug)]
pub struct Walk {
    pub span: Span,
    pub base: String,
    pub first_child: bool,
    pub siblings: usize,
    /// Dev hydratable output: the last step checks the element's tag
    /// (`_$getFirstChild(base, "tag")` or `_$getNextSibling(<walk so far>, "tag")`).
    pub check: Option<String>,
}

impl Walk {
    /// Whether it is one `firstChild` or `nextSibling` read, which nothing else can observe.
    pub fn is_single_step(&self) -> bool {
        self.check.is_none() && usize::from(self.first_child) + self.siblings == 1
    }
}

/// A creation-time statement of a root's setup.
#[derive(Debug)]
pub enum Operation<'p> {
    /// `_$claimElement(element)`.
    ClaimElement {
        element: String,
    },
    /// `element._$owner = _$getOwner()`.
    OwnerContext {
        element: String,
        span: Span,
    },
    /// `_$insert(parent, value, marker)`.
    Insert(InsertCall<'p>),
    /// `_$insert(parent, createComponent(...), marker)`: a component child, inserted as the
    /// value its call returns.
    InsertNode(NodeInsert<'p>),
    /// An attribute written once.
    Write(WriteCall),
    Event(EventCall),
    Ref(RefCall),
    /// The root's one effect for its dynamic attributes.
    Effect(EffectCall),
    /// `_$spread(el, props, skipChildren[, undefined, tag[, location]])`.
    Spread(SpreadCall<'p>),
}

/// The props of an element with a spread, applied by the runtime.
#[derive(Debug)]
pub struct SpreadCall<'p> {
    pub element: String,
    pub spread: &'p solid_plan::Spread,
    /// The key each attribute prop is written as, in order (`prop:` dropped for a stateful
    /// property).
    pub keys: Vec<String>,
    /// `inlineStyles: false`: a `style` prop is a getter of `(() => { return v; })()`.
    pub wrap_style: bool,
    /// The element has JSX children, which the runtime then leaves alone.
    pub skip_children: bool,
    /// `sourceNames.bindings`: the tag, and with `locations` the first spread's location.
    pub label: Option<Label>,
}

/// A value an attribute writes.
#[derive(Debug, Default)]
pub enum AttrValue {
    /// The source expression, moved.
    Source(ExprRef),
    /// A string attribute's text.
    Text(String),
    /// A valueless attribute: `true`.
    #[default]
    True,
    /// A value folded from the source expression (rebuilt, spanned like it).
    Folded(solid_plan::Confident, ExprRef),
    /// An object attribute rebuilt from its source: the properties `keep` (every one when
    /// `None`), the confident values in `folds` replaced by literals as Babel folds them.
    Object {
        source: ExprRef,
        keep: Option<Vec<u32>>,
        folds: Vec<(u32, solid_plan::Fold)>,
    },
    /// The value of a property split out of the object (or class array) `container`, folded
    /// when `fold` says so.
    Part {
        container: ExprRef,
        value: ExprRef,
        fold: Option<solid_plan::Fold>,
    },
    /// `(() => { return value; })()`: a style with `inlineStyles` off (a text value as a
    /// template literal), spanned `span`.
    NoInline(Box<AttrValue>, Span),
}

/// How one attribute write compiles (Babel's `setAttr`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteShape {
    /// `_$style(el, v[, prev])`.
    Style,
    /// `_$className(el, v[, prev])`.
    ClassName,
    /// `text.data = v` (a dynamic `textContent`).
    Data,
    /// `_$setProperty(el, name, v)`.
    SetProperty(String),
    /// `el.name = v`, with `?? ""` for an input or textarea value.
    Member { name: String, coalesce: bool },
    /// `_$setStatefulProperty(el, name, v)` (dev), with `?? ""` for an input value.
    Stateful { name: String, coalesce: bool },
    /// `_$setAttributeNS(el, namespace, name, v)`.
    SetAttributeNs {
        namespace: &'static str,
        name: String,
    },
    /// `_$setAttribute(el, name, v)`.
    SetAttribute(String),
    /// `_$setStyleProperty(el, name, v)`; `unwrap` writes the right side of `x = v`.
    StyleProperty { name: String, unwrap: bool },
    /// `el.classList.toggle(name, v)`, the value `!!`-coerced when `coerce`.
    ClassToggle { name: String, coerce: bool },
}

#[derive(Debug)]
pub struct WriteCall {
    pub span: Span,
    pub element: String,
    pub shape: WriteShape,
    pub value: AttrValue,
}

/// How an event handler is attached.
#[derive(Debug)]
pub enum EventForm {
    /// `el.$$click = handler` (and `el.$$clickData = data`) for `[handler, data]`.
    DelegatedBound { strict: bool, data: Option<bool> },
    /// `el.$$click = handler`.
    Delegated,
    /// `_$addEvent(el, "click", handler, true)`.
    DelegatedHelper { strict: bool },
    /// `el.addEventListener("click", e => handler(data, e))`, or the handler itself.
    ListenerBound { data: bool, strict: bool },
    /// `el.addEventListener("click", handler)`.
    Listener,
    /// `_$addEvent(el, "click", handler)`.
    Helper { strict: bool },
}

#[derive(Debug)]
pub struct EventCall {
    pub span: Span,
    pub element: String,
    pub event: String,
    pub value: ExprRef,
    pub form: EventForm,
}

#[derive(Debug)]
pub struct RefCall {
    pub span: Span,
    pub element: String,
    pub value: ExprRef,
    pub kind: solid_plan::RefKind,
    /// `_ref$` when the ref is not applied directly.
    pub ref_id: Option<String>,
}

/// One attribute an effect keeps up to date.
#[derive(Debug)]
pub struct EffectSlot {
    pub span: Span,
    /// Where the attribute starts in the source (a split property's attribute), for the label.
    pub offset: u32,
    pub element: String,
    pub tag: String,
    pub key: String,
    pub value: AttrValue,
    /// A class toggle's value, read as `!!value`.
    pub negate: bool,
    pub shape: WriteShape,
    /// Read through `_$readShallow` (a `class`/`style` value that may be a proxy).
    pub read_shallow: bool,
    /// A stateful DOM property (guarded by `heldRead` in a shared effect).
    pub stateful: bool,
    /// The value is a zero-argument call of a function expression: a single slot's effect runs
    /// that function.
    pub called_function: bool,
}

#[derive(Debug)]
pub struct EffectCall {
    pub span: Span,
    /// The effect helper's local (`_$effect`).
    pub local: String,
    pub slots: Vec<EffectSlot>,
    /// Claim targets with a binding here: claimed at the effect's tail under `owner`.
    pub claims: Vec<String>,
    pub owner: Option<String>,
    pub label: Option<Label>,
}

#[derive(Debug)]
pub struct InsertCall<'p> {
    /// The parent element's span, which the call carries.
    pub span: Span,
    pub parent: String,
    pub value: HoleValue<'p>,
    /// The hole's span, which its wrappers carry.
    pub value_span: Span,
    pub shape: Shape,
    /// Hydratable output: the value runs in an owner scope of its own (`_$scope(...)`).
    pub scope: Option<Scope>,
    pub marker: Option<Marker>,
    pub label: Option<Label>,
}

/// How a hole's value is handed to `_$scope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// It is a function, or an arrow called in place: as it is.
    Function,
    /// `() => { return value(); }`.
    Call,
}

#[derive(Debug)]
pub struct NodeInsert<'p> {
    /// The parent element's span, which the call carries.
    pub span: Span,
    pub parent: String,
    pub node: NodeLayout<'p>,
    pub marker: Option<Marker>,
}

/// What a hole inserts.
#[derive(Debug, Clone, Copy)]
pub enum HoleValue<'p> {
    /// The source expression, moved.
    Source(ExprRef),
    /// A lowered `<Show>`'s ternary.
    Show(&'p solid_plan::ShowTernary),
}

/// How a hole's value is wrapped.
#[derive(Debug)]
pub enum Shape {
    Raw,
    Thunk,
    Callee,
    /// Universal output: the value is a root with setup, lowered in place to an arrow called at
    /// once before the hole is wrapped, and handed on as that arrow (Babel's zero-argument call
    /// unwrapping of the lowered value).
    LoweredCallee,
    Condition {
        condition: Condition,
        /// The hoisted memo's name, when the condition memoizes its test.
        memoized: Option<String>,
    },
}

#[derive(Debug)]
pub enum Marker {
    Node(String),
    Null,
    /// Hydratable output: the end of a `<!$>`…`<!/>` pair, and the server-rendered nodes the
    /// insert starts from.
    Hydration {
        end: String,
        current: String,
    },
}

/// A `sourceNames.bindings` label: `{ name, loc }`.
#[derive(Debug)]
pub struct Label {
    pub name: String,
    pub loc: Option<String>,
}

/// What one native template root emits.
#[derive(Debug)]
pub struct RootLayout<'p> {
    /// The root element's span, which its template call and setup carry.
    pub span: Span,
    /// The `_tmpl$` the root clones; `None` for a hydrating root that has none (a document
    /// shell or `$ServerOnly` element, adopted as the server rendered it).
    pub template: Option<String>,
    /// Hydratable output: the root is adopted from the server-rendered DOM
    /// (`_$getNextElement(_tmpl$)`) instead of cloned.
    pub hydrate: bool,
    /// Hydratable output: `_$runHydrationEvents()` ends the setup, for a delegated event or a
    /// spread in the root.
    pub replay_events: bool,
    /// The root element's `_el$`, allocated for every native root.
    pub element: String,
    pub declarations: Vec<Declaration>,
    pub operations: Vec<Operation<'p>>,
}

/// What one JSX node lowered in place emits: an expression, with setup statements for a
/// template root or a component.
#[derive(Debug)]
pub enum NodeLayout<'p> {
    Template(RootLayout<'p>),
    Component(Box<ComponentLayout<'p>>),
    Fragment(FragmentLayout<'p>),
    /// A universal root: renderer calls instead of a template.
    Native(Box<NativeLayout<'p>>),
}

/// A component call: what its plan says, and the names and nested layouts decided for it.
#[derive(Debug)]
pub struct ComponentLayout<'p> {
    pub plan: &'p Component,
    /// The `_ref$` of each ref that is not passed as it is, in prop order.
    pub ref_ids: Vec<String>,
    /// The layout of each element, component or fragment child, in order.
    pub children: Vec<NodeLayout<'p>>,
    /// `sourceNames.components`: the tag and its location.
    pub label: Option<Label>,
    /// The props are merged with `mergeProps`.
    pub merge: bool,
}

/// A fragment's value: what its plan says, and the layout of each node child in order.
#[derive(Debug)]
pub struct FragmentLayout<'p> {
    pub plan: &'p Fragment,
    pub children: Vec<NodeLayout<'p>>,
    /// What an array of several children is spanned like: the first child (the DOM), or the
    /// fragment (universal output).
    pub array_span: oxc_span::Span,
}

impl RootLayout<'_> {
    /// Whether the root needs setup statements, or is just its template call.
    pub fn has_setup(&self) -> bool {
        !self.declarations.is_empty() || !self.operations.is_empty() || self.replay_events
    }
}

#[derive(Debug, Default)]
pub struct Layout<'p> {
    pub roots: FxHashMap<RootKey, NodeLayout<'p>>,
    pub templates: Vec<Template>,
    /// Delegated events in first-registration order, for `_$delegateEvents([...])`.
    pub delegated_events: Vec<String>,
    /// The `this` captures, and where each goes.
    pub captures: Vec<solid_plan::Capture>,
    /// The name each captured `this` is written as, by its `ThisExpression` node.
    pub this_names: FxHashMap<oxc_syntax::node::NodeId, String>,
}

pub struct DomEmitter<'o> {
    pub options: &'o DomOptions<'o>,
    /// Native elements become universal renderer calls ([`universal`]); components,
    /// fragments and holes lower as in the DOM, under the options universal output shares
    /// ([`UniversalOptions::shared`]).
    pub(crate) universal: bool,
}

impl<'o> DomEmitter<'o> {
    pub fn new(options: &'o DomOptions<'o>) -> Self {
        Self {
            options,
            universal: false,
        }
    }

    /// The universal output mode, its options as [`UniversalOptions::shared`] gives them.
    pub fn universal(options: &'o DomOptions<'o>) -> Self {
        Self {
            options,
            universal: true,
        }
    }

    /// Whether this is the universal output mode.
    pub fn is_universal(&self) -> bool {
        self.universal
    }

    /// Where `helper`'s import prints, in the mode's fixed order.
    pub(crate) fn helper_rank(&self, helper: &str) -> u32 {
        if self.universal {
            universal::helper_rank(helper)
        } else {
            helper_rank(helper)
        }
    }

    /// Where built-ins print: after every helper, in the order they are first used.
    pub(crate) fn built_in_rank(&self) -> u32 {
        if self.universal {
            universal::HELPERS.len() as u32
        } else {
            HELPERS.len() as u32
        }
    }

    /// Lays out every root of `program` in the order legacy lowers them
    /// ([`solid_plan::traverse`]), then validates the templates in registration order.
    pub fn layout<'p>(
        &self,
        program: &oxc_ast::ast::Program<'_>,
        plans: &'p Plans,
        names: &mut Names<'_>,
        imports: &mut Imports,
        source: &str,
    ) -> Result<Layout<'p>, Refusal> {
        let mut lowering = RootLowering {
            emitter: self,
            plans,
            names,
            imports,
            source,
            layout: Layout::default(),
        };
        let mode = if self.universal {
            solid_plan::Mode::Universal
        } else {
            solid_plan::Mode::Dom
        };
        let order = solid_plan::traverse(program, plans, &mut lowering, mode)?;
        let mut layout = lowering.layout;
        if !order.captures.is_empty() {
            let names: FxHashMap<RootKey, &str> = order
                .captures
                .iter()
                .flat_map(|capture| {
                    capture
                        .roots
                        .iter()
                        .map(|&root| (root, capture.name.as_str()))
                })
                .collect();
            layout.this_names = plans
                .this_sites
                .iter()
                .filter_map(|(&node, owner)| Some((node, (*names.get(owner)?).to_owned())))
                .chain(
                    order
                        .captured_tags
                        .iter()
                        .map(|key| (plans.this_tags[key], names[key].to_owned())),
                )
                .collect();
            layout.captures = order.captures;
        }
        if self.options.validate {
            for template in &layout.templates {
                if let Some(error) =
                    solid_html::validate::markup_error(source, template.span, &template.closed)
                {
                    return Err(Refusal::Error(error));
                }
            }
        }
        Ok(layout)
    }
}

/// Lays out each root when the traversal reaches it, and describes its output.
pub(crate) struct RootLowering<'e, 'o, 'n, 't, 'p> {
    pub(crate) emitter: &'e DomEmitter<'o>,
    pub(crate) plans: &'p Plans,
    pub(crate) names: &'n mut Names<'t>,
    pub(crate) imports: &'n mut Imports,
    pub(crate) source: &'e str,
    pub(crate) layout: Layout<'p>,
}

impl Lower for RootLowering<'_, '_, '_, '_, '_> {
    type Error = Refusal;

    fn capture_name(&mut self) -> String {
        self.names.fresh("_self$")
    }

    fn lower(
        &mut self,
        key: RootKey,
        _placement: solid_plan::Placement,
        shape: bool,
        inline: &mut dyn solid_plan::Inline<Self>,
    ) -> Result<solid_plan::Shape, Refusal> {
        let plans = self.plans;
        let root = plans.root(key);
        // Universal output lowers some of a root's nested roots while it lays the root out.
        let inline =
            (self.emitter.universal && !root.nested.is_empty()).then(|| lower::reborrow(inline));
        let laid_out = Lowering::new(self, inline).node(&root.node)?;
        let shape = if shape {
            shape::node(&laid_out)
        } else {
            shape::setup_only(&laid_out)
        };
        self.layout.roots.insert(key, laid_out);
        Ok(shape)
    }
}

/// Registers a template, deduplicated on its markup (the first registration keeps its name,
/// flag and location).
pub(crate) fn register(
    templates: &mut Vec<Template>,
    names: &mut Names<'_>,
    template: lower::TemplateHtml,
    flag: Option<u8>,
    span: Span,
) -> String {
    if let Some(existing) = templates.iter().find(|t| t.html == template.html) {
        return existing.name.clone();
    }
    let name = names.fresh("_tmpl$");
    templates.push(Template {
        name: name.clone(),
        html: template.html,
        closed: template.closed,
        flag,
        span,
    });
    name
}

/// Refuses, before any analysis, what the DOM emitter refuses on syntax alone: a textarea's
/// literal default value (which the DOM would move into its content), which the plan's precheck
/// saw. Every JSX element belongs to a planned root, so this changes no outcome, only how fast
/// the refusal comes.
pub fn precheck(prechecked: &solid_plan::Prechecked) -> Result<(), solid_plan::Unsupported> {
    match prechecked.literal_textarea {
        Some(span) => Err(solid_plan::Unsupported::new(span, "textarea value")),
        None => Ok(()),
    }
}
