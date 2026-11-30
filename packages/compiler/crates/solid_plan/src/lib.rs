//! The render plan: what each JSX root *means*, independent of the output mode.
//!
//! A plan is built for every JSX root on the untouched tree, after analysis and before any pass
//! changes anything. It owns its data and refers to the tree by `NodeId` only: no oxc
//! references, and no output-mode decisions (no template strings, walks, markers or names;
//! those belong to the emitters).
//!
//! The builder implements a subset of the constructs `docs/legacy-dom-inventory.md` lists, and
//! answers [`Unsupported`] for the whole module as soon as it meets anything outside it. The
//! types cover the rest, so a later slice fills in a variant instead of reshaping the plan.

pub use confident::ConfidentValue;
use oxc_span::Span;
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
pub use solid_semantic::StaticValue;

mod build;
mod capture;
mod component;
pub mod confident;
mod coverage;
mod foreign;
mod layout;
mod precheck;
pub mod show;
pub mod text;

pub use build::build;
pub use capture::{CapturePlan, CaptureSite};
pub use component::{guarded_ref_member, is_component_tag};
pub use coverage::Coverage;
pub use layout::{Capture, CapturePlacement, Dropped, LayOut, lay_out};
pub use precheck::{
    MODULE_DECLARATION_POSITION, Prechecked, REF_OPTIONAL_TARGET, member_tag_error, precheck,
};

/// Options that change what a root means (not how a mode prints it).
#[derive(Clone, Debug, Default)]
pub struct PlanOptions<'o> {
    /// Memoize the tests of conditional holes (`wrapConditionals`).
    pub wrap_conditionals: bool,
    /// The components imported from the runtime when no binding shadows them (`builtIns`).
    pub built_ins: &'o [String],
    /// `<Show>` is rewritten to the ternary it renders before the transform (`lowerShow`, with
    /// `wrapConditionals` and a memo wrapper): the module the runtime is imported from.
    pub lower_show: Option<&'o str>,
    /// Plan what the universal emitter reads beyond the rest: every attribute as written (the
    /// removed 1.x forms and `_hk` too), and a child hole's conditions decided on the branches
    /// as they are once their JSX is lowered (the universal transform lowers it first).
    pub universal: bool,
    /// A memo helper is configured (`memoWrapper`): with [`PlanOptions::universal`], what a
    /// lowered fragment's dynamic child reads as.
    pub memo_wrapper: bool,
    /// Dynamic mode (with [`PlanOptions::universal`]): the native tags the DOM renderer lays
    /// out, compared as written. Every other native element is the universal renderer's, and
    /// one that a component or fragment holds under a DOM element is left for it
    /// ([`PlanNode::Foreign`]).
    pub dom_elements: Option<&'o [String]>,
}

impl PlanOptions<'_> {
    /// Whether the universal renderer lays out the native element `tag`.
    pub fn universal_tag(&self, tag: &str) -> bool {
        self.universal
            && !self
                .dom_elements
                .is_some_and(|elements| elements.iter().any(|element| element == tag))
    }
}

/// The code of an internal compile error: an invariant of the rebuild broke, on input no valid
/// module reaches. Public surface.
pub const INTERNAL: &str = "solid/internal";

/// Why the rebuild stops on a module: the first construct met that it does not implement yet
/// (the caller compiles the module some other way), or a broken invariant ([`Self::internal`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsupported {
    pub span: Span,
    pub reason: &'static str,
    /// An invariant broke: reported as an internal compile error, never compiled another way.
    pub internal: bool,
}

impl Unsupported {
    pub fn new(span: Span, reason: &'static str) -> Self {
        Self {
            span,
            reason,
            internal: false,
        }
    }

    /// An invariant that no valid input breaks, named by `invariant`.
    pub fn internal(span: Span, invariant: &'static str) -> Self {
        Self {
            span,
            reason: invariant,
            internal: true,
        }
    }

    /// The internal compile error ([`INTERNAL`]), for a broken invariant.
    pub fn internal_error(&self) -> Option<solid_kernel::Diagnostic> {
        self.internal.then(|| {
            solid_kernel::Diagnostic::error(
                INTERNAL,
                self.span,
                format!(
                    "Internal compiler error ({}). Please report this module at \
                     https://github.com/solidjs/solid/issues",
                    self.reason
                ),
            )
        })
    }
}

/// Every JSX root of a module.
#[derive(Debug, Default)]
pub struct Plans {
    pub roots: FxHashMap<RootKey, Root>,
    /// Every root, in the order the plan made it: source pre-order (a root before the roots in
    /// its expressions, a lowered `<Show>`'s consequent after the roots in the `<Show>`'s
    /// attributes). Roots are laid out, and their names allocated, in this order.
    pub order: Vec<RootKey>,
    /// Each `const _self$ = this;`: the roots that write it and where it goes, in the order the
    /// captures are made.
    pub captures: Vec<CapturePlan>,
    /// The coverage pragmas legacy moves onto `children` getters (`coverage`).
    pub coverage: Coverage,
    /// The roots not nested in another root's expressions, in source order.
    pub top_level: Vec<RootKey>,
    /// The `<Show>` callbacks lowered to their bodies, by their child container's expression.
    pub show_callbacks: rustc_hash::FxHashSet<NodeId>,
    /// Each `this` legacy replaces with a `_self$` capture (in an expression or a nested tag),
    /// by the root whose pre-pass replaces it (Babel's `transformThis`).
    pub this_sites: FxHashMap<NodeId, RootKey>,
    /// The roots whose pre-pass captures `this` (grouped and placed in [`Plans::captures`]).
    pub this_capturers: rustc_hash::FxHashSet<RootKey>,
    /// Dynamic mode: the universal elements a component or fragment holds under a DOM element
    /// ([`PlanNode::Foreign`]). Each is a root of its own (`RootKey::Jsx`), built where its
    /// parent's output holds it, from its parent's expressions.
    pub foreign: rustc_hash::FxHashSet<NodeId>,
}

impl Plans {
    pub fn root(&self, key: RootKey) -> &Root {
        &self.roots[&key]
    }

    /// Whether `key` is built from its parent's expressions, where the parent's output holds it:
    /// a lowered `<Show>`'s consequent, or another renderer's element.
    pub fn built_in_parent(&self, key: RootKey) -> bool {
        match key {
            RootKey::ShowBody { .. } | RootKey::ShowCallbackBody { .. } => true,
            RootKey::Jsx(node) => self.foreign.contains(&node),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }
}

/// Source roots, and the roots legacy synthesized before classifying (`<Show>` lowering).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum RootKey {
    Jsx(NodeId),
    ShowBody { show: NodeId },
    ShowCallbackBody { show: NodeId },
}

#[derive(Debug)]
pub struct Root {
    pub key: RootKey,
    /// The root element's or fragment's span.
    pub span: Span,
    /// The JSX node the root is: its element or fragment, a lowered `<Show>`'s element for its
    /// consequent (its children), or a callback's body. The traversal and the splicers find
    /// the root by it, never by its span.
    pub jsx: NodeId,
    pub node: PlanNode,
    pub site: RootSite,
    /// The root whose pre-pass replaces this root's `this` with the `_self$` capture: itself
    /// when it has no parent or a non-arrow function stands between them, else its parent's.
    pub this_owner: RootKey,
    /// Roots inside this root's expressions, in source order.
    pub nested: Vec<RootKey>,
    /// The root whose expressions hold this one.
    pub parent: Option<RootKey>,
}

/// Where a root sits, which decides where its setup code goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootSite {
    /// Anywhere an expression is lowered in place.
    Expression,
    /// The initializer of declarator `declarator` of a variable declaration (`statement`, the
    /// `VariableDeclaration` node, exported or not) that sits directly in a statement list: the
    /// setup goes before the statement, and the declarators ahead of this one split off first.
    VarInit {
        statement: NodeId,
        declarator: usize,
    },
    /// The argument of a `return` that sits directly in a statement list: setup goes before it.
    Return { statement: NodeId },
    /// A class property's value (`property`, the `PropertyDefinition`).
    ClassField { property: NodeId },
    /// The expression body of an arrow that is a class property's value: the body becomes a
    /// block.
    ArrowClassField { property: NodeId },
}

#[derive(Debug)]
pub enum PlanNode {
    Element(Element),
    Component(Component),
    /// JSX text, whitespace-trimmed as JSX trims it, entities as written; `span` is the text's.
    Text {
        value: String,
        span: Span,
    },
    Insert(Insert),
    Fragment(Fragment),
    /// Dynamic mode: a universal element a component or fragment holds under a DOM element,
    /// which the DOM layout leaves raw for the universal renderer (a root of its own, laid out
    /// later: [`Plans::foreign`]).
    Foreign(NodeId),
}

#[derive(Debug)]
pub struct Element {
    pub node: NodeId,
    pub span: Span,
    pub tag: String,
    /// The universal renderer lays it out ([`PlanOptions::universal_tag`]), and it is planned
    /// as the universal transform reads it; else the DOM's.
    pub universal: bool,
    /// In source order, empty containers and `_hk` dropped (kept on a universal element), values
    /// decoded or folded. The per-mode normalization (dedupe, special-case properties, style
    /// merging) is the emitter's.
    pub attrs: Vec<AttrSlot>,
    pub spread: Option<Spread>,
    /// Values that fold to the empty string are not children: they render nothing.
    pub children: Vec<PlanNode>,
    /// Where the last value that folds to the empty string was written: the number of
    /// `children` before it. Babel's `findLastElement` still counts it as content that ends
    /// the template, so no child before it is the last one.
    pub empty_value_at: Option<usize>,
    pub children_source: ChildrenSource,
    pub flags: ElementFlags,
    /// The first `xmlns` attribute's string value, which decides the namespace a root is
    /// parsed in.
    pub xmlns: Option<String>,
    /// The first of its attributes that is a form Solid 2.0 removed (left out of `attrs`, but
    /// planned as written on a universal element).
    pub removed: Option<RemovedAttribute>,
    /// A `<select>`'s or an `<option>`'s selection as its attributes and text write it, on an
    /// element without a spread.
    pub selection: Option<Box<Selection>>,
}

/// What a `<select>` or an `<option>` says of which options are selected, as written: the
/// server marks them in its markup.
#[derive(Debug)]
pub enum Selection {
    /// A `<select>`'s last `value` attribute: its value, and the indexes in `Element::attrs` of
    /// the slots planned from every `value` attribute (none from an empty container). SSR
    /// leaves them all out of a bound select, as if the earlier duplicates were not written.
    Select {
        slots: Vec<usize>,
        value: SelectionValue,
    },
    /// An `<option>`: its value, and its last `selected` attribute with a value.
    Option {
        value: OptionValue,
        selected: Option<SelectionValue>,
        /// The first `value` or `selected` attribute holding JSX, else the one child that does
        /// (when the text is the value): where the server, which reads them again to mark the
        /// option, reports [`OPTION_VALUE_JSX`].
        jsx: Option<Span>,
    },
}

/// The code of the compile error for JSX in an `<option>`'s `value`, `selected` or text (its
/// one child) where the server reads it again to mark the selected option: the copy would build
/// the JSX a second time. Public surface.
pub const OPTION_VALUE_JSX: &str = "solid/option-value-jsx";

#[derive(Debug)]
pub enum SelectionValue {
    /// Written without a value.
    Bare,
    /// A string, as written (entities not decoded); `span` is the literal's.
    Text { text: String, span: Span },
    /// An empty expression container.
    Empty,
    /// An expression container's expression.
    Expression {
        value: ExprRef,
        /// What it folds to as an attribute's value.
        confident: Option<Confident>,
        /// What it folds to as a child's text.
        folded: Option<StaticValue>,
        /// A boolean literal as written.
        boolean: Option<bool>,
    },
}

/// An `<option>`'s value.
#[derive(Debug)]
pub enum OptionValue {
    /// Its last `value` attribute with a value.
    Attribute(SelectionValue),
    /// No `value`: its text, entities decoded, whitespace collapsed.
    Text(String),
    /// No `value`: its one child, an expression that is not known at compile time.
    Child(ExprRef),
    /// No `value`, and children that are not text alone (markup, or several with a runtime
    /// one).
    Unknown,
}

/// A Solid 1.x attribute form 2.0 removed, on a native element (`classList`, `on:`,
/// `oncapture:`, `attr:`, `bool:`, `use:`): a compile error that names its replacement, where
/// the web transforms lower the element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedAttribute {
    /// The name as written: `classList`, or `namespace:name`.
    pub key: String,
    pub span: Span,
}

impl RemovedAttribute {
    /// Whether `key` (as written) is a removed form.
    pub fn is_removed(key: &str) -> bool {
        key == "classList"
            || key.split_once(':').is_some_and(|(namespace, _)| {
                matches!(namespace, "on" | "oncapture" | "attr" | "bool" | "use")
            })
    }

    /// The migration message for the attribute on `<tag>` (Babel's `removedAttributeMessage`).
    pub fn message(&self, tag: &str) -> String {
        let key = self.key.as_str();
        let Some((namespace, name)) = key.split_once(':') else {
            return format!(
                "`classList` on <{tag}> was removed in Solid 2.0. \
                 Use `class` with an object or array instead: `class={{{{ active: isActive() }}}}` \
                 or `class={{[\"base\", {{ active: isActive() }}]}}`."
            );
        };
        let removed = format!(
            "`{key}` on <{tag}> uses the `{namespace}:` namespace, which was removed in Solid 2.0."
        );
        match namespace {
            "on" | "oncapture" => format!(
                "{removed} Use a camelCase handler such as `onClick={{handler}}` for Solid events, \
                 or a `ref` callback that calls `addEventListener` for listener options or custom event names."
            ),
            "attr" => format!(
                "{removed} Attributes are the default in 2.0: write `{name}={{value}}` \
                 (or `prop:{name}` to set a DOM property)."
            ),
            "bool" => format!(
                "{removed} Boolean values add or remove the attribute in 2.0: write `{name}={{condition}}`."
            ),
            _ => format!(
                "{removed} Use a `ref` directive factory instead: `ref={{{name}(options)}}`, \
                 or `ref={{{name}}}` without options; arrays compose (`ref={{[a, b]}}`)."
            ),
        }
    }
}

/// What an element's source says about it beyond its tag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElementFlags {
    /// A custom element or customized built-in: a `-` in the tag, or an `is` attribute.
    pub custom_element: bool,
    /// `<img>` or `<iframe>` with a `loading` attribute.
    pub lazy_media: bool,
    /// An `<input>` that may be a checkbox or radio: its `type` is not a known other kind.
    pub maybe_checkable: bool,
    /// `a[href]` or `form[action]`: claimed at creation by the element-claim contract.
    pub claim_target: bool,
    /// An attribute written as an expression container whose expression is not a string or
    /// number literal (empty containers included), whatever it folds to.
    pub expression_attrs: bool,
    /// An attribute the DOM transform writes at runtime whatever its value: `textContent`,
    /// `innerHTML`, `innerText`, a `prop:` attribute, a valued `<select value>`, or a stateful
    /// property beside its `default` form (Babel's `detectExpressions`).
    pub runtime_named_attrs: bool,
    /// A `style` attribute with a value (written at runtime when styles are not inlined).
    pub style_attribute: bool,
    /// The element has JSX children at all, whitespace-only text and empty containers included.
    pub has_jsx_children: bool,
    /// More than one child renders content (Babel's `checkLength`): whitespace-only text that
    /// starts with a line break does not count, a run of spaces does.
    pub several_children: bool,
    /// A `$ServerOnly` attribute: the element renders on the server only, so a hydrating
    /// client adopts it without a template.
    pub server_only: bool,
    /// A `<script>` or `<style>` in SVG or MathML content (Babel's `isInForeignContent`): its
    /// text parses as markup, so markup written as a string escapes it.
    pub foreign_raw_text: bool,
}

/// Where an element's children come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildrenSource {
    Jsx,
    /// A `children` attribute on an element without JSX children.
    ChildrenAttribute,
}

#[derive(Debug)]
pub enum AttrSlot {
    /// Known at compile time: the template carries it.
    Inline {
        name: String,
        value: InlineValue,
        span: Span,
        /// A string attribute's literal span; the attribute's for any other value.
        text_span: Span,
        /// The container expression it came from, and whether that was a literal as written
        /// (a mode that writes the value at runtime moves it; a folded value is rebuilt).
        expression: Option<(ExprRef, bool)>,
    },
    /// Written at runtime, once or in an effect.
    Write {
        name: String,
        value: PlanExpr,
        kind: WriteKind,
        /// The value reads something reactive (tags do not count).
        dynamic: bool,
        /// The value reads something reactive or holds JSX.
        dynamic_with_tags: bool,
        span: Span,
        /// A static-marker comment precedes the value.
        marked: bool,
        /// The value evaluates at compile time to something no template holds (`null`,
        /// `undefined`, an object or array of known values).
        confident: bool,
        /// A string, template, binary, object, or array of those: a value that cannot be a
        /// proxy, so a `class`/`style` effect reads it as it is.
        fresh: bool,
        /// The value is `null`.
        null: bool,
        /// The value evaluates at compile time to `null` or `undefined`.
        nullish: bool,
        /// The value is a template literal whose every part has text (no lone surrogate).
        template: bool,
        /// The value is a zero-argument call of a function expression (`(() => v)()`): what
        /// reads it can run the function itself.
        called_function: bool,
        /// An object literal, property by property (the DOM splits `style` and `class` objects
        /// and folds the confident values of the rest).
        object: Option<Box<ObjectValue>>,
        /// A `class` array of string literals ending in an object literal (`["a", { b: c }]`).
        class_array: Option<Box<ClassArray>>,
        /// For a child property (`innerHTML`, `textContent`, `innerText`) or a textarea's
        /// `value` or `defaultValue`, the value planned as a child: a mode may render it as the
        /// element's content.
        child: Option<Box<Insert>>,
    },
    /// A `children` attribute with a value, on an element without a spread: content, not an
    /// attribute. The DOM renders the one [`ChildrenSource::ChildrenAttribute`] promotes; a
    /// mode whose last child property is the content reads every one here, in order.
    Children(Box<ChildrenAttribute>),
    Event {
        name: String,
        handler: Handler,
        delegated: bool,
        span: Span,
        /// The handler reads something reactive (tags do not count), and no static marker
        /// precedes it.
        dynamic: bool,
    },
    Ref(RefShape),
}

/// A `children` attribute's value, as an attribute's (folded) and as a child's.
#[derive(Debug)]
pub struct ChildrenAttribute {
    pub span: Span,
    /// The value known at compile time: a string (entities decoded), or an expression folded as
    /// an attribute's is.
    pub folded: Option<InlineValue>,
    /// The expression planned as a child (`span` the attribute's), when it does not fold.
    pub child: Option<Insert>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InlineValue {
    /// Written without a value.
    Bare,
    /// A string attribute, entities decoded.
    Text(String),
    /// An expression folded at compile time.
    Folded(Confident),
}

/// A value an attribute expression folds to.
#[derive(Clone, Debug, PartialEq)]
pub enum Confident {
    Str(String),
    Num(f64),
    Bool(bool),
}

/// An object literal written as an attribute value.
#[derive(Debug)]
pub struct ObjectValue {
    pub properties: Vec<ObjectProperty>,
}

impl ObjectValue {
    /// Whether Babel folds a value of the object in place.
    pub fn folds(&self) -> bool {
        self.properties
            .iter()
            .any(|property| property.fold.is_some())
    }
}

/// One property of an object attribute value.
#[derive(Debug)]
pub struct ObjectProperty {
    pub span: Span,
    pub key: ObjectKey,
    /// The value, or a spread's argument.
    pub value: ExprRef,
    /// What the value evaluates to at compile time.
    pub evaluated: Option<ConfidentValue>,
    /// `null` or `undefined` as written (a style property that sets nothing).
    pub nullish: bool,
    /// What the value is printed as: Babel folds a confident value that is not a literal in
    /// place, and the values of a nested object.
    pub fold: Option<Fold>,
    /// The value reads something reactive (tags do not count).
    pub dynamic: bool,
    /// A static-marker comment precedes the value (not for a shorthand property).
    pub marked: bool,
    /// The value is a unary expression: a class toggle's effect reads it without `!!`.
    pub unary: bool,
    /// `name = value`: a style property write sets the right side.
    pub assigns_identifier: bool,
    /// The value is a zero-argument call of a function expression.
    pub called_function: bool,
}

/// What Babel's in-place folding makes of a value.
#[derive(Clone, Debug, PartialEq)]
pub enum Fold {
    /// The literal it evaluates to, spanned like it.
    Literal(Confident),
    /// An object literal whose properties at these indices fold.
    Object(Vec<(u32, Fold)>),
}

/// An object property's key, as the style and class splitting read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectKey {
    /// An identifier, string or number key; `quoted` for a string.
    Static { name: String, quoted: bool },
    /// A key with no text (a BigInt, a string with a lone surrogate).
    Unnamed { quoted: bool },
    /// `[key]`: whether the key evaluates at compile time, and whether it reads something
    /// reactive.
    Computed { confident: bool, dynamic: bool },
    /// `...value`.
    Spread,
}

/// `class={["a", "b", { c: d }]}`: the leading strings and the final object.
#[derive(Debug)]
pub struct ClassArray {
    pub strings: Vec<String>,
    pub object: ObjectValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteKind {
    Attribute,
    NamespacedAttribute,
    Property,
    StyleProperty,
    Style,
    ClassName,
    ClassToggle,
    TextContent,
}

#[derive(Debug)]
pub struct Handler {
    pub value: PlanExpr,
    /// The bound data of `onClick={[handler, data]}`.
    pub data: Option<PlanExpr>,
    /// A function expression, or a name bound to a function: attached without a wrapper.
    pub resolvable: bool,
    /// An identifier, function or literal: it reads nothing when the handler is bound.
    pub plain: bool,
    /// `[handler, data]`: whether each part is plain.
    pub bound: Option<BoundHandler>,
    /// A zero-argument call of a function expression (`(() => h)()`): what reads it can run the
    /// function itself.
    pub called_function: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundHandler {
    pub handler_plain: bool,
    /// `None` without a data element.
    pub data_plain: Option<bool>,
    /// The first element after the data, which the DOM drops with the rest.
    pub extra: Option<NodeId>,
}

#[derive(Debug)]
pub struct RefShape {
    pub value: PlanExpr,
    pub kind: RefKind,
    pub span: Span,
    /// Evaluating the value calls something (a call, `new`, a tagged template or `import()`
    /// outside any function in it): it can run setup.
    pub calls: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    /// A constant identifier, function or array: applied directly.
    Callable,
    /// An assignable expression: called when a function, assigned otherwise.
    Assignable,
    /// An assignable member whose object or key holds JSX (`store.refs[<u /> ? 0 : 1]`): its
    /// object, and its key when `computed`, are evaluated once into temps, in source order, and
    /// the member of the temps is read, then called when a function and assigned otherwise.
    AssignableOnce { computed: bool },
    /// Anything else: called when a function.
    Other,
}

/// The attributes of a native element with a spread, in source order: one props value the
/// runtime's `spread` applies. `ref` stays an attribute slot.
#[derive(Debug)]
pub struct Spread {
    pub entries: Vec<SpreadEntry>,
    /// Where the first spread attribute starts, for `sourceNames.locations`.
    pub offset: u32,
}

#[derive(Debug)]
pub enum SpreadEntry {
    /// `{...value}`.
    Source {
        value: ExprRef,
        span: Span,
        form: SpreadForm,
        /// The value reads something reactive (tags do not count), a static marker before it
        /// or not.
        dynamic: bool,
        /// The value is a zero-argument call of a plain callee (not a call or a member access).
        plain_call: bool,
    },
    /// An attribute, as the prop `name` (as written: `prop:x`, `ns:x`).
    Prop {
        name: String,
        span: Span,
        value: SpreadValue,
        /// A string value's literal span; the attribute's for any other value.
        text_span: Span,
    },
    /// `$key`, the element's identity among keyed siblings.
    Key {
        span: Span,
        value: SpreadValue,
        /// A string value's literal span; the attribute's for any other value.
        text_span: Span,
    },
}

/// How a spread's source is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpreadForm {
    /// As written (it reads nothing reactive).
    Raw,
    /// `() => { return value; }`.
    Thunk,
    /// A zero-argument call of a plain callee: the callee itself.
    Callee,
    /// Opened by a static marker: `{ ...value }`.
    Marked,
}

#[derive(Debug)]
pub enum SpreadValue {
    /// Written without a value: `true`.
    Bare,
    /// A string, entities decoded.
    Text(String),
    /// An expression; a getter when it reads something reactive.
    Expression {
        value: ExprRef,
        /// It reads something reactive (tags do not count), unless a static marker precedes it.
        dynamic: bool,
        /// It reads something reactive or holds JSX, unless a static marker precedes it.
        dynamic_with_tags: bool,
        /// A `true`, `false`, number or string literal (with text) as written, unfolded.
        literal: Option<Confident>,
        /// The container's expression is a JSX element or fragment as written.
        jsx: bool,
        /// The expression container's span.
        container: Span,
        /// A zero-argument call of a function expression.
        called_function: bool,
        /// On a universal element: what Babel's in-place folding makes of the value (a
        /// confident value that is not a literal, or an object's confident property values).
        fold: Option<Fold>,
        /// On a universal element: a dynamic conditional or logical value's inline
        /// transformation (`wrapConditionals`), its branches as written.
        condition: Option<Condition>,
    },
}

#[derive(Debug)]
pub struct Component {
    pub node: NodeId,
    pub span: Span,
    /// The opening element's span: where `sourceNames.locations` points.
    pub opening_span: Span,
    pub callee: Callee,
    /// The tag as written (`Home`, `Ui.Button`, `this.Row`), for `sourceNames.components`.
    pub label: String,
    /// In source order, children last.
    pub props: Vec<PropEntry>,
    /// The JSX children, empty text and empty containers dropped.
    pub children: Vec<ComponentChild>,
    /// The span a `children` getter takes when coverage pragmas lead it (they print ahead of
    /// it; an initialized `children` keeps the component's span).
    pub children_pragma: Option<Span>,
    /// The first JSX child's span (whitespace text included), which an array of several children
    /// carries.
    pub children_span: Span,
    /// More than one child survives Babel's `filterChildren` (empty containers and text that
    /// starts with a line break and is all whitespace dropped): the count Babel's SSR
    /// `transformComponentChildren` wraps dynamic children by, which can exceed `children`.
    pub several_children: bool,
}

/// What a component tag calls.
#[derive(Debug)]
pub enum Callee {
    /// An unshadowed built-in, imported from the runtime.
    BuiltIn(String),
    /// An identifier tag as written.
    Identifier(String),
    /// `object.property` (a property that is not an identifier is read with a string key).
    Member {
        object: Box<Callee>,
        property: String,
        span: Span,
    },
    /// `this`, in the root's own tag (anywhere else it is captured).
    This { span: Span },
    /// A captured `this` (the `ThisExpression` node, in [`Plans::this_sites`]): `_self$`.
    CapturedThis { node: NodeId, span: Span },
}

/// One component prop. Every entry carries its attribute's span.
#[derive(Debug)]
pub enum PropEntry {
    /// Written without a value: `name: true`.
    Bare { name: String, span: Span },
    /// A string, entities decoded; `value_span` is the literal's.
    Text {
        name: String,
        span: Span,
        value: String,
        value_span: Span,
    },
    /// An expression container's value.
    Value {
        name: String,
        span: Span,
        value: ExprRef,
        form: PropForm,
    },
    /// `{...value}`: flushes the props written so far into their own object.
    Spread {
        value: ExprRef,
        span: Span,
        /// Read through `() => value`, which forces `mergeProps`.
        dynamic: bool,
    },
    /// `ref`: the container's expression, written without its TypeScript wrappers.
    Ref {
        span: Span,
        value: ExprRef,
        kind: ComponentRef,
    },
}

impl PropEntry {
    /// A `ref` whose target the protocol drops: nothing is written for it.
    pub fn is_dropped_ref(&self) -> bool {
        matches!(
            self,
            PropEntry::Ref {
                kind: ComponentRef::Dropped,
                ..
            }
        )
    }

    /// A `ref` written without an expression (`ref`, `ref="x"`): no ref target.
    pub fn is_literal_ref(&self) -> bool {
        match self {
            PropEntry::Bare { name, .. } | PropEntry::Text { name, .. } => name == "ref",
            PropEntry::Value { .. } | PropEntry::Spread { .. } | PropEntry::Ref { .. } => false,
        }
    }
}

/// How a prop's expression is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropForm {
    /// `name: value` (it reads nothing reactive).
    Static,
    /// `get name() { return value; }`.
    Getter,
    /// A getter returning the condition with its tests memoized inline (`wrapConditionals`).
    Condition(Condition),
    /// A getter whose body is the statements of a zero-argument arrow called in place.
    InlinedCall,
}

/// How a component `ref` applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentRef {
    /// A constant, function or array: passed as it is.
    Direct,
    /// A call, evaluated once in the component's setup: `ref(r$) { typeof … && applyRef }`.
    Call,
    /// An assignable target: `ref(r$) { var _ref$ = v; … ? applyRef : v = r$ }`.
    Assignable,
    /// An assignable member whose object or key holds JSX: as [`ComponentRef::Assignable`],
    /// with its object (and its key when `computed`) in temps first, so each is evaluated
    /// once ([`RefKind::AssignableOnce`]).
    AssignableOnce { computed: bool },
    /// Anything else (`a ? b : c`): no assignment fallback exists, so the protocol drops the
    /// prop (universal output still names a `_ref$` for it).
    Dropped,
}

/// One child of a component.
#[derive(Debug)]
pub enum ComponentChild {
    /// JSX text, trimmed and with HTML entities decoded.
    Text { value: String, span: Span },
    /// An expression container: `span` is the container's.
    Expression {
        value: ExprRef,
        span: Span,
        /// Reads something reactive, JSX tags included.
        dynamic: bool,
        /// A dynamic condition with its tests memoized inline (`wrapConditionals`).
        condition: Option<Condition>,
    },
    /// `{...value}` (`span` is the spread child's).
    Spread {
        value: ExprRef,
        span: Span,
        dynamic: bool,
    },
    /// An element, component or fragment, lowered in place.
    Node(PlanNode),
}

#[derive(Debug)]
pub struct Fragment {
    pub span: Span,
    pub children: Vec<FragmentChild>,
}

/// One child of a fragment.
#[derive(Debug)]
pub enum FragmentChild {
    /// JSX text, trimmed and with HTML entities decoded.
    Text { value: String, span: Span },
    /// An expression container (`span`): as written when it reads nothing reactive, else behind
    /// `memo` in the hole shape given.
    Expression {
        value: ExprRef,
        span: Span,
        hole: Option<Hole>,
    },
    /// `{...value}`: behind `memo(() => value)` when dynamic.
    Spread {
        value: ExprRef,
        span: Span,
        dynamic: bool,
    },
    /// An element, component or fragment, lowered in place.
    Node(PlanNode),
    /// A `<Show>` lowered to its ternary (`{ternary}`), behind `memo` in the hole shape given
    /// when it reads something reactive.
    Show {
        ternary: ShowTernary,
        span: Span,
        hole: Option<Hole>,
    },
}

/// `when ? <>children</> : fallback`, which `lowerShow` writes for a `<Show>` (`void 0` for a
/// missing part), every generated node spanned like the element.
#[derive(Debug)]
pub struct ShowTernary {
    /// The `<Show>` element.
    pub show: NodeId,
    pub span: Span,
    pub when: ExprRef,
    /// The children's fragment, the root [`RootKey::ShowBody`], or a callback's body, the root
    /// [`RootKey::ShowCallbackBody`]: lowered when the ternary is.
    pub body: Option<RootKey>,
    pub fallback: Option<ExprRef>,
    /// The callback whose body is the consequent.
    pub callback: Option<ShowCallbackBody>,
}

/// A `<Show>` callback child `{u => body}`, lowered to its body with each `u()` a copy of
/// `when` and each bare `u` an arrow returning one.
#[derive(Debug)]
pub struct ShowCallbackBody {
    /// The callback, its child container's expression.
    pub callback: ExprRef,
    /// Each `u()` call in the body, replaced by a copy of `when`.
    pub calls: Vec<NodeId>,
    /// Each bare `u` in the body (a component prop's value), replaced by
    /// `() => { return when; }` spanned like it.
    pub bare: Vec<NodeId>,
}

#[derive(Debug)]
pub struct Insert {
    /// The child's expression.
    pub value: PlanExpr,
    pub kind: InsertKind,
    /// The expression container's (or spread child's) span.
    pub span: Span,
    /// What the expression folds to with the bindings visible at the root: the markup it is
    /// inlined as when the children are lowered one by one.
    pub folded: Option<StaticValue>,
    /// It folds without any binding (literals and the global number constants): what ends a
    /// run of adjacent holes, and what counts as text around one.
    pub literal: bool,
    /// The raw sibling before it is a non-empty expression container, so it can continue a run
    /// of holes.
    pub follows_expression: bool,
    /// A `{...value}` spread child.
    pub spread: bool,
    /// The value is a function (`{() => x}`, TypeScript wrappers looked through): read later,
    /// like a dynamic hole, though nothing in it is dynamic now.
    pub function: bool,
    /// What the hole hands on is a function expression as written, with no TypeScript wrapper
    /// around it: the value of a [`Hole::Raw`], the callee of a [`Hole::Callee`]. A wrapper
    /// that needs a function takes it as it is.
    pub bare_function: bool,
    /// The value can render nodes when it is read (Babel's `canChildSlotAllocateIds`): anything
    /// but a value that is a primitive by its shape, looked through conditionals, logical
    /// operands, sequences, assignments, arrays and TypeScript wrappers. A spread child always
    /// can.
    pub renders_nodes: bool,
    /// How the value is inserted when it is a hole.
    pub hole: Hole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertKind {
    /// Known at compile time: part of the markup.
    Static,
    /// Read once.
    Once,
    /// Re-read reactively.
    Dynamic,
}

/// How a hole's value reaches `insert`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hole {
    /// As written (it reads nothing reactive).
    Raw,
    /// Behind `() => { return value; }`.
    Thunk,
    /// A zero-argument call of a plain callee: the callee itself.
    Callee,
    /// A conditional or logical expression, its test memoized where that pays
    /// (`wrapConditionals`).
    Condition(Condition),
}

/// What Babel's `transformCondition` does to a `?:` / logical expression, node by node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// Left as written (a static test, or no dynamic branch).
    Unchanged,
    /// `test ? a : b` with a dynamic test and branch: the test (`!!`-coerced unless it is a
    /// boolean expression) is memoized; a branch that is itself a condition is transformed
    /// inline.
    Ternary {
        booleanize: bool,
        consequent: Option<Box<Condition>>,
        alternate: Option<Box<Condition>>,
    },
    /// `l || r` / `l ?? r` whose left is logical: the left spine is transformed.
    Chain(Box<Condition>),
    /// `l && r` with a dynamic `l` and `r`: `_c$() ? r : l`, or `_c$() && r` when `l` is a
    /// boolean expression.
    And { bool_left: bool },
}

impl Condition {
    /// Whether the outermost transformation memoizes a test (and so hoists `_c$`).
    pub fn memoizes(&self) -> bool {
        match self {
            Condition::Unchanged => false,
            Condition::Ternary { .. } | Condition::And { .. } => true,
            Condition::Chain(inner) => inner.memoizes(),
        }
    }
}

/// What an output expression comes from. A source expression may be used more than once
/// (`<Show>`'s `when`), so emitters clone as well as move.
#[derive(Debug)]
pub enum PlanExpr {
    Source(ExprRef),
    Folded(StaticValue),
    Synth(Synth),
    /// A lowered `<Show>`'s ternary.
    Show(Box<ShowTernary>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExprRef(pub NodeId);

/// Expressions no source node holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synth {
    Undefined,
    True,
}
