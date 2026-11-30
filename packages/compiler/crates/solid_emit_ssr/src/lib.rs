//! The SSR output mode: each native root becomes a template of string parts that the runtime's
//! `ssr` joins with the root's escaped holes.
//!
//! Emission has two steps, so nothing changes the tree before every root is known to be
//! supported:
//!
//! 1. [`SsrEmitter::layout`] decides each root's output in emit order: its template parts (the
//!    templates registered and deduplicated as they are met), its `_v$` temps and what each holds,
//!    and the helpers it imports, with one shared [`Names`] and [`Imports`]. It answers
//!    [`Refusal::Unsupported`] for anything outside the implemented subset, and
//!    [`Refusal::Error`] for the compile errors legacy reports while lowering a root (a removed
//!    attribute, a fragment child, markup a browser would parse differently).
//! 2. [`build`] turns a layout into nodes for the `jsx` pass to splice, moving the hole
//!    expressions out of the root's JSX. Where a root's temps are declared (before its statement,
//!    or bare in the scope Babel's `Scope.push` picks) is the splicer's: it depends on the code
//!    around the root, which the splicer walks.
//!
//! Implemented: native roots at every site (static attributes, text, folded expressions, nested
//! elements, child holes and runtime attributes; `prop:` and event handlers dropped), templates
//! deduplicated after the ASCII conversion, component calls and fragments with the elements they
//! lower in place, native elements with a spread (`ssrElement`), `validate` as each template is
//! finished, the removed-attribute and fragment-child errors.

#![deny(clippy::wildcard_enum_match_arm)]

use oxc_span::Span;
use rustc_hash::FxHashMap;
use solid_kernel::{Diagnostic, Imports, Names};
use solid_plan::{
    Component, Condition, ExprRef, Fragment, Lower, ObjectValue, PlanNode, Plans, RootKey,
    ShowTernary, Unsupported,
};

mod attrs;
pub mod build;
mod build_component;
mod build_spread;
mod component;
mod condition;
mod escape;
pub mod hoist;
mod lower;
mod shape;
mod spread;
mod template;

pub use build::{Builder, Built, build_node, build_prelude, const_this, iife};

pub struct SsrOptions<'o> {
    pub module_name: &'o str,
    pub hydratable: bool,
    pub validate: bool,
    /// Memoize the tests of conditional holes.
    pub wrap_conditionals: bool,
    /// The memo helper (`memo` by default); `None` when `memoWrapper` is off.
    pub memo_wrapper: Option<&'o str>,
    /// `sourceNames.components`: keep `createComponent` and name each call.
    pub component_names: bool,
    /// `sourceNames.locations`: the root-relative path each component's `loc` starts with.
    pub location_base: Option<&'o str>,
    /// `hoistProps`: share the shape of component props objects.
    pub hoist_props: bool,
    /// `dev`: a hoisted getter checks its receiver.
    pub dev: bool,
}

/// Why the SSR emitter does not produce output for a module.
#[derive(Debug)]
pub enum Refusal {
    Unsupported(Unsupported),
    /// The compile error legacy reports.
    Error(Diagnostic),
}

impl solid_plan::Stop for Refusal {
    fn is_refusal(&self) -> bool {
        matches!(self, Refusal::Unsupported(_))
    }
}

impl From<Unsupported> for Refusal {
    fn from(unsupported: Unsupported) -> Self {
        Refusal::Unsupported(unsupported)
    }
}

/// The helpers in the order their imports print, fixed by the transform rather than by use
/// (the built-ins follow, in first-use order).
const HELPERS: &[&str] = &[
    "memo",
    "scope",
    "escape",
    "ssr",
    "ssrHydrationKey",
    "ssrSelect",
    "ssrIn",
    "ssrOption",
    "ssrAttribute",
    "ssrClassName",
    "ssrStyle",
    "ssrStyleProperty",
    "ssrStyleProperties",
    "ssrGroup",
    "ssrElement",
    "ssrElementAttribute",
    "mergeProps",
    "createComponent",
    "applyRef",
    "ssrLinkClaim",
];

fn helper_rank(name: &str) -> u32 {
    HELPERS
        .iter()
        .position(|helper| *helper == name)
        .expect("a known helper") as u32
}

/// A registered template: its parts, joined by the root's values at runtime.
#[derive(Debug)]
pub struct Template {
    pub name: String,
    pub parts: Vec<String>,
}

/// What a root, or a node lowered in place inside one, emits.
#[derive(Debug)]
pub enum NodeLayout<'p> {
    Template(TemplateLayout<'p>),
    Component(ComponentLayout<'p>),
    Fragment(FragmentLayout<'p>),
    Spread(SpreadLayout<'p>),
}

/// A root's output, and where the temps it assigns are declared.
#[derive(Debug)]
pub struct RootLayout<'p> {
    pub node: NodeLayout<'p>,
    /// When the root was lowered, among the module's roots: the order legacy declares the temps
    /// of several roots in one scope.
    pub order: usize,
    /// The temps of the templates lowered in place inside the root (a component's or a
    /// fragment's elements), declared bare in the scope around the root, in the order legacy
    /// pushes them (each template's when it is finished).
    pub bare: Vec<String>,
}

/// A native element: `_$ssr(_tmpl$N, ...values)`, after the temps it assigns.
#[derive(Debug)]
pub struct TemplateLayout<'p> {
    /// The element's span, which its call, declarations and assignments carry.
    pub span: Span,
    pub template: String,
    /// How many parts the template has: values are passed only to one of several.
    pub parts: usize,
    /// The values joining the parts, in order.
    pub values: Vec<Value<'p>>,
    /// The temps, in the order they are assigned (stateful properties' last).
    pub temps: Vec<Temp<'p>>,
}

/// A component call: `Comp(props)`, or `_$createComponent(Comp, props, "Comp"[, "loc"])` with
/// `sourceNames.components`; inside `(() => { var _ref$ = …; return call; })()` when a ref
/// calls something.
#[derive(Debug)]
pub struct ComponentLayout<'p> {
    pub plan: &'p Component,
    /// The `_ref$` of each ref evaluated once, in prop order.
    pub ref_ids: Vec<String>,
    /// The layouts of the node children, in order.
    pub children: Vec<NodeLayout<'p>>,
    /// `sourceNames.components`: the tag, and with `.locations` where it is written.
    pub label: Option<Label>,
    /// The props objects are merged (several, or a dynamic spread).
    pub merge: bool,
    /// A dynamic child of several is behind `memo` (the helper is on).
    pub memo: bool,
}

/// A native element with a spread (Babel's SSR `createElement`):
/// `_$ssrElement("tag", props, children, hydrating[, skip, markup])`.
#[derive(Debug)]
pub struct SpreadLayout<'p> {
    pub element: &'p solid_plan::Element,
    /// The props: one source as it is, several as an array.
    pub sources: Vec<SpreadSource<'p>>,
    /// The children, in order: one alone, several as an array, none `undefined`.
    pub children: Vec<SpreadChild<'p>>,
    /// The children are behind `() => { return children; }` (hydratable output, a select).
    pub children_thunk: bool,
    /// Hydratable output lowers it as a template of its own: `ssrElement` allocates its key.
    pub hydrating: bool,
    /// The static attributes after the last spread, baked into markup: the `_sk$` predicate
    /// that skips their keys on every source, and the parts of the markup.
    pub tail: Option<(String, Vec<TailPart>)>,
    /// The refs that call something, evaluated (not applied) after the markup.
    pub refs: Vec<ExprRef>,
}

/// One props source of a spread element.
#[derive(Debug)]
pub enum SpreadSource<'p> {
    /// `{...value}`: as written, behind `() => { return value; }` when it reads something
    /// reactive, or the callee of a plain zero-argument call.
    Value { value: ExprRef, form: SourceForm },
    /// The attributes written since the last spread, as an object (`span` is the spread's
    /// after them, or the element's).
    Object {
        span: Span,
        props: Vec<SpreadProp<'p>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceForm {
    Raw,
    Thunk,
    Callee,
}

/// One attribute of a spread element's props object.
#[derive(Debug)]
pub struct SpreadProp<'p> {
    /// The key: the attribute's name as written, `$key` as `_key`.
    pub key: &'p str,
    pub span: Span,
    pub value: &'p solid_plan::SpreadValue,
    /// `get key() { return value; }`.
    pub getter: bool,
}

/// A part of a spread element's baked markup.
#[derive(Debug)]
pub enum TailPart {
    Text(String),
    /// `_$ssrElementAttribute("key", value)` (`span` is the attribute's).
    Attribute {
        key: String,
        value: ExprRef,
        span: Span,
    },
}

/// One child of a spread element.
#[derive(Debug)]
pub enum SpreadChild<'p> {
    /// Text, decoded and escaped: a string literal.
    Text { text: String, span: Span },
    /// A static expression's text, as a template of one part: `_$ssr(_tmpl$N)`.
    Template { name: String, span: Span },
    /// A hydration marker around a hole.
    Marker { text: &'static str, span: Span },
    /// A hole's value (a child expression or a component call), escaped as a template's is.
    Value(Init<'p>),
    /// A native element, lowered in place.
    Node(NodeLayout<'p>),
}

#[derive(Debug)]
pub struct Label {
    pub name: String,
    pub loc: Option<String>,
}

/// A fragment: `[]`, its one child, or an array of its children.
#[derive(Debug)]
pub struct FragmentLayout<'p> {
    pub plan: &'p Fragment,
    /// The layouts of the node children, in order.
    pub children: Vec<NodeLayout<'p>>,
}

/// One value of a template.
#[derive(Debug)]
pub enum Value<'p> {
    /// A temp, read where its hole is (spanned like the hole; a group's unspanned).
    Temp { name: String, span: Span },
    /// An attribute that reads nothing reactive, written in place.
    Attribute(Attribute<'p>),
}

/// `name = init`: a hole's value, evaluated before the template (Babel's `hoistExpression`).
#[derive(Debug)]
pub struct Temp<'p> {
    pub name: String,
    pub init: Init<'p>,
}

#[derive(Debug)]
pub enum Init<'p> {
    /// A child expression: escaped unless the element's text is raw, behind a thunk when it
    /// reads something reactive, in `_$scope(...)` when hydratable output reserves its ids.
    Child {
        value: ChildValue<'p>,
        span: Span,
        form: ChildForm<'p>,
        escape: bool,
        /// Rendered under a bound select's state: `_$ssrIn(_s$, () => value)` (after the
        /// escape, before the scope).
        select: Option<String>,
        scope: bool,
        /// A child property's object value (`textContent={{ a }}`, a textarea's `value`): its
        /// confident values folded to literals, as legacy writes an attribute's.
        fold: Option<&'p ObjectValue>,
    },
    /// `_$ssrHydrationKey()`: a hydratable template's key, after its tag.
    HydrationKey,
    /// An attribute that reads something reactive, behind a thunk: `() => { return v; }`, or
    /// for a quoted value Babel's `inlineCallExpression` (a zero-argument call's plain callee).
    Attribute(Attribute<'p>),
    /// `_ref$ = value`: a native ref, evaluated and dropped.
    Ref(ExprRef),
    /// `_$ssrGroup(() => [...], n)`: a run of attribute thunks and `textContent` holes, their
    /// bodies inlined (a member that is not a thunk as it is).
    Group(Vec<Init<'p>>),
    /// A component child: its call, escaped unless the element's text is raw.
    Component {
        layout: Box<ComponentLayout<'p>>,
        escape: bool,
        select: Option<String>,
    },
    /// A native child with a spread: its `_$ssrElement` call, neither escaped nor boxed.
    Spread {
        layout: Box<SpreadLayout<'p>>,
        select: Option<String>,
    },
    /// `_s$ = _$ssrSelect(value)`: a bound select's state (`span` is the select's).
    Select {
        span: Span,
        value: &'p solid_plan::SelectionValue,
    },
}

impl<'p> Init<'p> {
    /// A child hole whose value is written with `object`'s confident values folded.
    fn folding(mut self, object: Option<&'p ObjectValue>) -> Self {
        if let Init::Child { fold, .. } = &mut self {
            *fold = object;
        }
        self
    }
}

/// What a child hole holds.
#[derive(Debug, Clone, Copy)]
pub enum ChildValue<'p> {
    Source(ExprRef),
    /// A lowered `<Show>`: `when ? consequent : fallback`.
    Show(&'p ShowTernary),
    /// A hydratable `textContent`: `value || " "`, which a text node needs a character of.
    TextNode(ExprRef),
}

/// How a child hole's value is written.
#[derive(Debug)]
pub enum ChildForm<'p> {
    /// As it is (it reads nothing reactive).
    Raw,
    /// `() => { return value; }`.
    Thunk,
    /// Babel's `transformCondition`: `() => { return value; }` with its tests memoized inline,
    /// or with the outermost one hoisted into `memo`,
    /// `(() => { var _c$ = memo(() => test); return () => { return value; }; })()`.
    Condition {
        condition: &'p Condition,
        memo: Option<String>,
    },
}

/// An attribute's value (`span` is the attribute's), as Babel's SSR `transformAttributes`
/// writes it.
#[derive(Debug)]
pub struct Attribute<'p> {
    pub span: Span,
    pub form: AttributeForm<'p>,
    /// A link-claim anchor's dynamic link attribute: the temp its value is assigned to as it is
    /// evaluated (`_lv$ = value`), which the anchor's link hole reads.
    pub link: Option<String>,
}

/// A link attribute of a link-claim anchor, as its link hole reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkEntry {
    /// The string the attribute carries (a bare one's is empty).
    Static(String),
    /// The temp its hole assigns.
    Temp(String),
}

#[derive(Debug)]
pub enum AttributeForm<'p> {
    /// `_$ssrAttribute("name", v)`, `v` escaped for an attribute (an object's values folded).
    Escaped {
        name: String,
        value: ExprRef,
        object: Option<&'p ObjectValue>,
    },
    /// `((p) => p == null ? "" : _$ssrAttribute("class", _$ssrClassName(p)))(v)`, or with
    /// `_$ssrStyle` for `style`: the attribute omitted when its value is nullish.
    Nullable {
        class: bool,
        parameter: String,
        value: ExprRef,
    },
    /// The value between the quotes of ` key="…"`: a template literal, escaped.
    Quoted(ExprRef),
    /// A `style` object with no spread, its properties folded: `_$ssrStyleProperty("k:", v)`,
    /// or `_$ssrStyleProperties(...)` for several, between quotes.
    StyleObject {
        value: ExprRef,
        object: &'p ObjectValue,
    },
    /// `_$ssrStyle(v)` for a `style` object with a spread (its values folded), between quotes.
    StyleSpread {
        value: ExprRef,
        object: &'p ObjectValue,
    },
    /// A `class` object with no spread (Babel's `transformClasslistObject`): the static
    /// classes and `cond ? "key" : ""` per dynamic one, as a string, one value or a template
    /// literal, between quotes.
    ClassObject {
        value: ExprRef,
        object: &'p ObjectValue,
    },
    /// `_$ssrClassName(v)` for a `class` object with a spread (its values folded), between
    /// quotes.
    ClassSpread {
        value: ExprRef,
        object: &'p ObjectValue,
    },
    /// `_$ssrLinkClaim(_lk$N)` for an anchor whose link attributes are static (their object
    /// hoisted, one per set of entries), else `_$ssrLinkClaim({ href: _lv$, … })`.
    LinkClaim {
        hoisted: Option<String>,
        entries: Vec<(String, LinkEntry)>,
    },
    /// `_$ssrOption(value[, select][, own])`: whether an option is selected (Babel's
    /// `optionHole`), its select's state or `undefined`, `own` for its own `selected`.
    Option {
        value: OptionArgument,
        select: Option<String>,
        own: Option<OptionArgument>,
    },
}

/// An argument of `_$ssrOption`.
#[derive(Debug)]
pub enum OptionArgument {
    /// A string (spanned like the option).
    Text(String),
    /// `1`.
    One,
    /// A copy of a source expression (the attribute or child keeps it).
    Copy(ExprRef),
}

impl AttributeForm<'_> {
    /// Between the quotes of a written ` key="…"` (else the whole attribute).
    pub fn quoted(&self) -> bool {
        match self {
            AttributeForm::Escaped { .. }
            | AttributeForm::Nullable { .. }
            | AttributeForm::LinkClaim { .. }
            | AttributeForm::Option { .. } => false,
            AttributeForm::Quoted(_)
            | AttributeForm::StyleObject { .. }
            | AttributeForm::StyleSpread { .. }
            | AttributeForm::ClassObject { .. }
            | AttributeForm::ClassSpread { .. } => true,
        }
    }
}

/// Registers a template's parts after the ASCII conversion, deduplicated on them (the first
/// registration keeps its name); returns its name and part count.
pub(crate) fn register(
    templates: &mut Vec<Template>,
    names: &mut Names<'_>,
    parts: Vec<String>,
) -> (String, usize) {
    register_as_written(templates, names, template::ascii_parts(parts))
}

/// Registers a template's parts as written (a raw-text spread element's child), deduplicated
/// on them.
pub(crate) fn register_as_written(
    templates: &mut Vec<Template>,
    names: &mut Names<'_>,
    parts: Vec<String>,
) -> (String, usize) {
    let count = parts.len();
    if let Some(existing) = templates.iter().find(|t| t.parts == parts) {
        return (existing.name.clone(), count);
    }
    let name = names.fresh("_tmpl$");
    templates.push(Template {
        name: name.clone(),
        parts,
    });
    (name, count)
}

/// What the module declares once, after its imports and bare temps, in this order.
#[derive(Debug, Default)]
pub struct Prelude {
    pub templates: Vec<Template>,
    /// The link-attribute objects of static link-claim anchors, deduplicated on their entries:
    /// `var _lk$N = { href: "/a" };`.
    pub link_objects: Vec<(String, Vec<(String, String)>)>,
    /// The skip predicates of spread elements' baked attributes, deduplicated on their keys:
    /// `var _sk$N = k => k === "a" || k === "b";`.
    pub skips: Vec<(String, Vec<String>)>,
}

#[derive(Debug, Default)]
pub struct Layout<'p> {
    pub roots: FxHashMap<RootKey, RootLayout<'p>>,
    pub prelude: Prelude,
    /// Each `const _self$ = this;` and where it goes.
    pub captures: Vec<solid_plan::Capture>,
    /// The `_self$` each captured `this` is written as, by node.
    pub this_names: FxHashMap<oxc_syntax::node::NodeId, String>,
    /// The source subtrees (first and last node) a laid-out root's output drops: the roots in
    /// them are never laid out.
    pub(crate) dropped: solid_plan::Dropped,
}

pub struct SsrEmitter<'o> {
    pub options: &'o SsrOptions<'o>,
}

impl<'o> SsrEmitter<'o> {
    pub fn new(options: &'o SsrOptions<'o>) -> Self {
        Self { options }
    }

    /// Lays out every root of `program` in source order ([`Plans::order`]), each root a
    /// parent's output drops left out; a root's compile error is the first in that order.
    pub fn layout<'p>(
        &self,
        program: &oxc_ast::ast::Program<'_>,
        plans: &'p Plans,
        extents: &solid_semantic::Extents,
        names: &mut Names<'_>,
        imports: &mut Imports,
        source: &str,
    ) -> Result<Layout<'p>, Refusal> {
        // Batch 5 (C3): the traversal still lays every root out first, into scratch state, and
        // checks the roots the loop below lays out and the captures it makes.
        let traversed = {
            let mut names = names.clone();
            let mut imports = imports.clone();
            let mut lowering = RootLowering {
                emitter: self,
                plans,
                names: &mut names,
                imports: &mut imports,
                source,
                extents,
                layout: Layout::default(),
            };
            match solid_plan::traverse(
                program,
                plans,
                extents,
                &mut lowering,
                solid_plan::Mode::Ssr,
            ) {
                Ok(order) => Some(order),
                Err(Refusal::Unsupported(refusal)) => return Err(Refusal::Unsupported(refusal)),
                Err(Refusal::Error(_)) => None,
            }
        };
        let mut lowering = RootLowering {
            emitter: self,
            plans,
            names,
            imports,
            source,
            extents,
            layout: Layout::default(),
        };
        let captures = match solid_plan::lay_out(plans, &mut lowering, false) {
            Ok(captures) => captures,
            // The traversal laid out every root it reached without an error.
            Err(Refusal::Error(error)) if traversed.is_some() => {
                if std::env::var_os("SOLID_BATCH5_LOG").is_some() {
                    eprintln!("BATCH5 error only in the loop: {}", error.message);
                }
                return Err(Refusal::Unsupported(solid_plan::Unsupported::new(
                    oxc_span::Span::default(),
                    "layout order differs from the traversal",
                )));
            }
            Err(error) => return Err(error),
        };
        let mut layout = lowering.layout;
        if let Some(order) = traversed
            && let Err(difference) =
                solid_plan::check_layout(plans, &order, &layout.roots, &captures)
        {
            if std::env::var_os("SOLID_BATCH5_LOG").is_some() {
                eprintln!(
                    "BATCH5 Ssr {difference} @@ {}",
                    difference_snippets(source, &difference)
                );
            }
            return Err(Refusal::Unsupported(solid_plan::Unsupported::new(
                oxc_span::Span::default(),
                "layout order differs from the traversal",
            )));
        }
        if !captures.is_empty() {
            let names: FxHashMap<RootKey, &str> = captures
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
                .collect();
            layout.captures = captures;
        }
        Ok(layout)
    }
}

/// Lays out each root when the traversal reaches it, and describes its output.
struct RootLowering<'e, 'o, 'n, 't, 'p> {
    emitter: &'e SsrEmitter<'o>,
    plans: &'p Plans,
    names: &'n mut Names<'t>,
    imports: &'n mut Imports,
    source: &'e str,
    /// Which nodes hold which roots: the subtree an expression a root's output drops spans.
    extents: &'e solid_semantic::Extents,
    layout: Layout<'p>,
}

impl RootLowering<'_, '_, '_, '_, '_> {
    /// Lays `key` out, allocating its names now.
    fn lay_out_root(&mut self, key: RootKey) -> Result<&RootLayout<'_>, Refusal> {
        let root = self.plans.root(key);
        let order = self.layout.roots.len();
        let mut bare = Vec::new();
        let mut lowering = lower::Lowering::new(
            self.emitter,
            self.names,
            self.imports,
            &mut self.layout.prelude,
            &mut bare,
            self.source,
            self.extents,
            &mut self.layout.dropped,
        );
        let node = match &root.node {
            PlanNode::Element(element) if element.spread.is_some() => {
                NodeLayout::Spread(lowering.spread_element(element, true)?)
            }
            PlanNode::Element(element) => NodeLayout::Template(lowering.template(element)?),
            PlanNode::Component(component) => NodeLayout::Component(lowering.component(component)?),
            PlanNode::Fragment(fragment) => NodeLayout::Fragment(lowering.fragment(fragment)?),
            PlanNode::Text { .. } | PlanNode::Insert(_) | PlanNode::Foreign(_) => {
                unreachable!("not a root")
            }
        };
        Ok(self
            .layout
            .roots
            .entry(key)
            .insert_entry(RootLayout { node, order, bare })
            .into_mut())
    }
}

impl solid_plan::LayOut for RootLowering<'_, '_, '_, '_, '_> {
    type Error = Refusal;

    fn dropped(&self, jsx: oxc_syntax::node::NodeId) -> bool {
        self.layout.dropped.holds(jsx)
    }

    fn capture_name(&mut self) -> String {
        self.names.fresh("_self$")
    }

    fn lay_out(&mut self, key: RootKey) -> Result<(), Refusal> {
        self.lay_out_root(key).map(|_| ())
    }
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
        _inline: &mut dyn solid_plan::Inline<Self>,
    ) -> Result<solid_plan::Shape, Refusal> {
        let node = &self.lay_out_root(key)?.node;
        let shape = if shape {
            shape::node(&node)
        } else {
            // Only whether a root has setup matters to the traversal of roots that hold none.
            let setup = match &node {
                NodeLayout::Template(template) if !template.temps.is_empty() => {
                    vec![solid_plan::Stmt::Var(solid_plan::Out::none())]
                }
                NodeLayout::Template(_)
                | NodeLayout::Component(_)
                | NodeLayout::Fragment(_)
                | NodeLayout::Spread(_) => Vec::new(),
            };
            solid_plan::Shape {
                setup,
                value: solid_plan::Out::none(),
            }
        };
        Ok(shape)
    }
}

/// Batch 5 (C3, development): the source text of each span a layout difference names.
fn difference_snippets(source: &str, difference: &str) -> String {
    if let Some(dir) = std::env::var_os("SOLID_BATCH5_DUMP") {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut hasher);
        let _ = std::fs::write(
            std::path::Path::new(&dir).join(format!("{:016x}.tsx", hasher.finish())),
            source,
        );
    }
    let mut out = Vec::new();
    for part in difference.split("Span { start: ").skip(1) {
        let mut numbers = part
            .split(|c: char| !c.is_ascii_digit())
            .filter(|n| !n.is_empty());
        if let (Some(start), Some(end)) = (numbers.next(), numbers.next())
            && let (Ok(start), Ok(end)) = (start.parse::<usize>(), end.parse::<usize>())
        {
            let line = source[..start.min(source.len())].lines().count();
            out.push(format!(
                "{line}:{}",
                source.get(start..end).unwrap_or("?").replace('\n', " ")
            ));
        }
    }
    let head: String = source
        .lines()
        .find(|l| l.starts_with("//"))
        .unwrap_or("")
        .chars()
        .take(60)
        .collect();
    format!("{out:?} [{head}]")
}
