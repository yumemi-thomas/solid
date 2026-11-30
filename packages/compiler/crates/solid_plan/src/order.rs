//! The order roots are lowered in.
//!
//! Every generated name, the helper import order and the delegated-event order follow the order
//! legacy lowers roots in. That order comes from two walks over the module as it is being
//! rewritten (`shared/transform.rs`, `shared/statements.rs`):
//!
//! - The *transform walk* (`T`) processes each statement list: a `var` initializer or `return`
//!   that is JSX lowers with its setup hoisted before the statement; any other statement is
//!   walked, and each root met is lowered in place. A root's replacement is not walked.
//! - After each statement, and again over the whole list at its end, the *deferred walk* (`D`)
//!   goes through the output in document order: it lowers the raw JSX it meets and walks the
//!   replacement at once, and processes every function the transform walk has not processed
//!   yet with the transform walk (functions it has are skipped).
//!
//! So a root nested in another root's expressions is lowered where its parent's output puts it,
//! and when: with the parent's statement, or at the end of the list when the parent's setup is
//! hoisted before its statement. [`traverse`] replays both walks on the untouched tree, read-only:
//! when it reaches a root, it asks the emitter to lower (lay out) the root and to describe its
//! output as a [`Shape`]: where the root's source expressions end up, inside which generated
//! functions and statements. The emitter lays out roots in exactly legacy's order, with one shared
//! `Names` and `Imports`; nothing is spliced until every root is laid out.
//!
//! Only roots decide the order, so neither walk enters code that holds no root still to lower
//! (legacy walks it again at every list's end, to no effect).

use std::rc::Rc;

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_span::{GetSpan, Span};
use oxc_syntax::node::NodeId;
use oxc_syntax::scope::ScopeFlags;
use rustc_hash::{FxHashMap, FxHashSet};

use solid_semantic::Extents;

use crate::{ExprRef, Plans, RootKey, Unsupported};

/// A step from an expression to one of its parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `test` of `test ? a : b`.
    Test,
    Consequent,
    Alternate,
    /// The operands of a logical expression.
    Left,
    Right,
    /// The callee of a call.
    Callee,
    /// An element of an array literal.
    Element(u32),
    /// Babel's `unwrapExpressionArrow`: the body of an arrow without parameters that is an
    /// expression or one `return` of a value; anything else itself.
    Unwrapped,
}

/// Where a root's source expressions sit in its output, in document order. Generated code that
/// holds no source expression is left out, except where a statement or function exists.
#[derive(Debug)]
pub enum Out {
    /// A source expression (a root's container expression, or a part of one) placed as written.
    Source(ExprRef, Vec<Step>),
    /// A copy of a source expression (the left side of `a && b`, read twice).
    Clone(ExprRef, Vec<Step>),
    /// A generated function.
    Function(Body),
    /// A root no source node holds (a lowered `<Show>`'s consequent), written here as raw JSX;
    /// its source expressions are among this root's.
    Root(RootKey),
    /// Generated nodes holding these, in order.
    Seq(Vec<Out>),
}

impl Out {
    pub fn source(expression: ExprRef) -> Self {
        Out::Source(expression, Vec::new())
    }

    pub fn part(expression: ExprRef, steps: Vec<Step>) -> Self {
        Out::Source(expression, steps)
    }

    /// Generated code with no source expression in it.
    pub fn none() -> Self {
        Out::Seq(Vec::new())
    }

    /// `function () { return value; }`.
    pub fn returning(value: Out) -> Self {
        Out::Function(Body::Statements(vec![Stmt::Return(value)]))
    }

    /// `() => value`.
    pub fn concise(value: Out) -> Self {
        Out::Function(Body::Expression(Box::new(value)))
    }
}

/// A generated function's body.
#[derive(Debug)]
pub enum Body {
    /// `() => value`.
    Expression(Box<Out>),
    Statements(Vec<Stmt>),
    /// The body of a source zero-argument arrow called in place (`ExprRef` is the call), moved
    /// into a getter: its statements, or `return` of its expression.
    Inlined(ExprRef),
}

/// A generated statement.
#[derive(Debug)]
pub enum Stmt {
    Return(Out),
    /// `var name = value`.
    Var(Out),
    Expression(Out),
}

/// What a root lowers to: the statements that must run first, and its value.
#[derive(Debug)]
pub struct Shape {
    pub setup: Vec<Stmt>,
    pub value: Out,
}

impl Shape {
    /// In an expression the setup moves into an arrow called in place (DOM), or becomes the
    /// assignments of a sequence ahead of the value, its names declared elsewhere (SSR).
    fn in_place(self, mode: Mode) -> Out {
        if self.setup.is_empty() {
            return self.value;
        }
        match mode {
            Mode::Dom | Mode::Universal => {
                let mut statements = self.setup;
                statements.push(Stmt::Return(self.value));
                Out::Function(Body::Statements(statements))
            }
            Mode::Ssr => {
                let mut items: Vec<Out> = self
                    .setup
                    .into_iter()
                    .map(|statement| match statement {
                        Stmt::Return(out) | Stmt::Var(out) | Stmt::Expression(out) => out,
                    })
                    .collect();
                items.push(self.value);
                Out::Seq(items)
            }
        }
    }
}

/// How the output mode's transform walks differ (`ssr/transform.rs` against `dom/`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dom,
    /// A root's setup in an expression is a sequence of assignments, not an arrow called in
    /// place; a class property arrow's expression body is lowered at the field, whatever it is.
    Ssr,
    /// The DOM's walks, except at a class property: its value is walked at the field as any
    /// expression, an arrow's root body lowered in place.
    Universal,
}

/// Why lowering stopped: a refusal (the module compiles some other way) or a compile error.
pub trait Stop: From<Unsupported> {
    fn is_refusal(&self) -> bool;
}

impl Stop for Unsupported {
    fn is_refusal(&self) -> bool {
        true
    }
}

/// Lays out roots as the traversal reaches them.
pub trait Lower {
    type Error: Stop;

    /// Lowers `key` (allocating its names now), its setup going where `placement` says, and
    /// describes its output; when `shape` is false (the root holds no other root) only whether
    /// it has setup matters. `inline` runs the transform walk over one of the root's container
    /// expressions now, for an emitter that lowers the roots in it while it lays `key` out.
    fn lower(
        &mut self,
        key: RootKey,
        placement: Placement,
        shape: bool,
        inline: &mut dyn Inline<Self>,
    ) -> Result<Shape, Self::Error>;

    /// Allocates the name of a new `this` capture (`_self$`), before the root that makes it
    /// is lowered.
    fn capture_name(&mut self) -> String;
}

/// The traversal, re-entered while a root is laid out (legacy's universal transform visits some
/// of a root's expressions in the middle of lowering it, lowering the roots in them first).
pub trait Inline<L: Lower + ?Sized> {
    /// The transform walk, now, over `expression` (one of the root's container expressions)
    /// at `steps`: the roots it meets are lowered in place and the functions it enters
    /// processed, so the deferred walk later finds them done.
    fn walk(&mut self, lower: &mut L, expression: ExprRef, steps: &[Step]) -> Result<(), L::Error>;

    /// Lowers `key`, a root no source node holds (a lowered `<Show>`'s consequent) among the
    /// root's, in place now.
    fn root(&mut self, lower: &mut L, key: RootKey) -> Result<(), L::Error>;
}

/// [`Inline`] when no root holds another: an expression of a root holds no root to lower.
struct Flat;

impl<L: Lower + ?Sized> Inline<L> for Flat {
    fn walk(&mut self, _: &mut L, _: ExprRef, _: &[Step]) -> Result<(), L::Error> {
        Ok(())
    }

    fn root(&mut self, _: &mut L, _: RootKey) -> Result<(), L::Error> {
        Ok(())
    }
}

/// [`Inline`] for the root being lowered.
struct InlineWalk<'s, 'c, 'p, 'r, 'a, L: Lower> {
    state: &'s mut State<'p, L>,
    /// The root's JSX; `None` for a root no source node holds.
    jsx: Option<Jsx<'r, 'a>>,
    /// The containers the root's expressions are among: its parent's, for a root no source
    /// node holds; else its own, found at the first walk.
    containers: Option<&'c Containers<'r, 'a>>,
    own: Option<Containers<'r, 'a>>,
}

impl<'p, 'r, 'a, L: Lower> InlineWalk<'_, '_, 'p, 'r, 'a, L> {
    /// The state, and the containers the root's expressions are among.
    fn parts(&mut self) -> (&mut State<'p, L>, &Containers<'r, 'a>) {
        let plans = self.state.plans;
        let containers = match (self.containers, self.jsx) {
            (Some(containers), _) => containers,
            (None, Some(jsx)) => self
                .own
                .get_or_insert_with(|| jsx.containers(&plans.show_callbacks)),
            (None, None) => unreachable!("a synthesized root is met in its parent's output"),
        };
        (&mut *self.state, containers)
    }
}

/// Runs `walk` as an inline walk, and returns its error.
fn inline_walk<L: Lower>(
    state: &mut State<'_, L>,
    walk: impl FnOnce(&mut State<'_, L>),
) -> Result<(), L::Error> {
    state.inline += 1;
    walk(state);
    state.inline -= 1;
    match state.error.take() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

impl<L: Lower> Inline<L> for InlineWalk<'_, '_, '_, '_, '_, L> {
    fn walk(&mut self, lower: &mut L, expression: ExprRef, steps: &[Step]) -> Result<(), L::Error> {
        let (state, containers) = self.parts();
        let Some(found) = containers.resolve(expression, steps) else {
            return Err(Unsupported::new(Span::default(), "output shape mismatch").into());
        };
        inline_walk(state, |state| state.walk_expression(lower, found, false))
    }

    fn root(&mut self, lower: &mut L, key: RootKey) -> Result<(), L::Error> {
        let (state, containers) = self.parts();
        let span = state.plans.root(key).span;
        inline_walk(state, |state| {
            state.lower_key(lower, key, None, Some(containers), span, Placement::InPlace);
        })
    }
}

/// The roots in the order they were lowered, and the `this` captures they made.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EmitOrder {
    pub roots: Vec<RootKey>,
    pub captures: Vec<Capture>,
    /// The roots of [`Plans::this_tags`] whose own tag's `this` was captured: those lowered
    /// inline.
    pub captured_tags: Vec<RootKey>,
}

/// One `const _self$ = this;` (Babel's `transformThis`): the roots that write it, and where it
/// goes.
#[derive(Debug, PartialEq, Eq)]
pub struct Capture {
    pub name: String,
    pub roots: Vec<RootKey>,
    pub placement: CapturePlacement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapturePlacement {
    /// At the top of this source function or arrow (an expression body becomes a block),
    /// spanned like it.
    FunctionTop(NodeId),
    /// Before this source statement (and the setup hoisted before it), in a class method.
    BeforeStatement(NodeId),
    /// Around this root's value: `(() => { const _self$ = this; return value; })()`.
    Wrap(RootKey),
    /// At the top of this class property arrow's body, before its root's value.
    ArrowField(RootKey),
}

/// A function the transform walk is inside (Babel's function parents).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// A class method's function: a capture goes before the statement.
    ClassMethod,
    /// A source function or arrow: a capture made inside goes at its top.
    Function,
    /// A function the output generated.
    Generated,
}

/// Replays legacy's walks over `program` for the output `mode`, lowering every root of `plans`
/// with `lower` in the order legacy lowers them.
pub fn traverse<L: Lower>(
    program: &Program<'_>,
    plans: &Plans,
    extents: &Extents,
    lower: &mut L,
    mode: Mode,
) -> Result<EmitOrder, L::Error> {
    // With no root inside another, the transform walk lowers every root, in document order,
    // and the deferred walks find nothing (the plan refuses JSX where the transform walk does
    // not reach it, except a class property arrow's body, which the DOM lowers after its class
    // and SSR at the field, skipping the arrow's parameters); a `this` capture needs the walk's
    // functions. Universal output lowers a declarator under TypeScript wrappers after the bare
    // roots of its declaration.
    let out_of_order = match mode {
        Mode::Dom => plans.deferred_class_arrows,
        Mode::Ssr => plans.block_class_arrows,
        Mode::Universal => plans.wrapped_beside_bare.is_some(),
    };
    // Legacy's SSR transform stops at the first error.
    let after_error = mode != Mode::Ssr && plans.lowered_after_error;
    if plans.roots.len() == plans.top_level.len()
        && plans.this_capturers.is_empty()
        && !out_of_order
        && !after_error
    {
        for &key in &plans.top_level {
            let placement = Placement::of_site(plans.root(key).site, mode);
            lower.lower(key, placement, false, &mut Flat)?;
        }
        return Ok(EmitOrder {
            roots: plans.top_level.clone(),
            captures: Vec::new(),
            captured_tags: Vec::new(),
        });
    }
    let mut state = State {
        plans,
        extents,
        mode,
        pending_roots: plans
            .roots
            .keys()
            .map(|&key| pending_key(plans, key))
            .collect(),
        pending_within: pending_within(plans),
        lowered: FxHashMap::default(),
        arrow_bodies: FxHashMap::default(),
        marked: FxHashSet::default(),
        deferred_bodies: FxHashSet::default(),
        order: Vec::with_capacity(plans.roots.len()),
        frames: Vec::new(),
        pending: None,
        captures: Vec::new(),
        class_method: false,
        wrapped_statements: FxHashSet::default(),
        inline: 0,
        captured_tags: Vec::new(),
        error: None,
        after_error: false,
    };
    Walker {
        state: &mut state,
        lower,
        deferred: false,
    }
    .visit_program(program);
    if let Some(error) = state.error {
        return Err(error);
    }
    if state.pending.is_some() {
        return Err(Unsupported::new(Span::default(), "this capture left unplaced").into());
    }
    if state.order.len() != plans.roots.len()
        && let Some(span) = state.unreached_root(program)
    {
        return Err(Unsupported::new(span, "JSX dropped from the output").into());
    }
    Ok(EmitOrder {
        roots: state.order,
        captures: state
            .captures
            .into_iter()
            .map(|(capture, placement)| Capture {
                name: capture.name,
                roots: capture.roots,
                placement: placement.expect("every capture is placed"),
            })
            .collect(),
        captured_tags: state.captured_tags,
    })
}

/// A capture being made: its name and roots, until it is placed.
struct Pending {
    name: String,
    roots: Vec<RootKey>,
}

/// A lowered root's output: the setup hoisted before its statement (empty in place), and the
/// value at its position.
#[derive(Debug)]
struct Lowered {
    setup: Vec<Stmt>,
    value: Out,
}

/// Where a root's setup goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// In an expression: inside an arrow called at once (DOM), or as the assignments of a
    /// sequence before the value, their names declared elsewhere (SSR).
    InPlace,
    /// Before the statement the root is a `var` initializer or `return` argument of.
    Hoisted,
    /// In the body of the class property arrow the root is the expression body of.
    ArrowBody,
}

impl Placement {
    /// Where a root that no other root holds goes, from its site.
    pub fn of_site(site: crate::RootSite, mode: Mode) -> Self {
        match site {
            crate::RootSite::VarInit { .. } | crate::RootSite::Return { .. } => Placement::Hoisted,
            crate::RootSite::ArrowClassField { .. } if mode == Mode::Dom => Placement::ArrowBody,
            crate::RootSite::Expression
            | crate::RootSite::ClassField { .. }
            | crate::RootSite::ArrowClassField { .. } => Placement::InPlace,
        }
    }
}

/// A function the transform walk processed, so the deferred walk skips it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum FunctionKey {
    Source(NodeId),
    /// A generated one, by the address of its body in a stored shape.
    Generated(usize),
}

/// A root's JSX node.
#[derive(Clone, Copy)]
enum Jsx<'r, 'a> {
    Element(&'r JSXElement<'a>),
    Fragment(&'r JSXFragment<'a>),
}

impl<'r, 'a> Jsx<'r, 'a> {
    fn of(expression: &'r Expression<'a>) -> Option<Self> {
        match expression {
            Expression::JSXElement(element) => Some(Jsx::Element(element)),
            Expression::JSXFragment(fragment) => Some(Jsx::Fragment(fragment)),
            _ => None,
        }
    }

    fn key(self) -> RootKey {
        RootKey::Jsx(self.node())
    }

    fn span(self) -> Span {
        match self {
            Jsx::Element(element) => element.span,
            Jsx::Fragment(fragment) => fragment.span,
        }
    }

    fn node(self) -> NodeId {
        match self {
            Jsx::Element(element) => element.node_id(),
            Jsx::Fragment(fragment) => fragment.node_id(),
        }
    }

    /// The root's container expressions, which its shape refers to (and those of the
    /// `<Show>` callbacks `callbacks` names, which lower to their bodies).
    fn containers(self, callbacks: &FxHashSet<NodeId>) -> Containers<'r, 'a> {
        let mut found = Vec::new();
        match self {
            Jsx::Element(element) => element_containers(element, &mut found, callbacks),
            Jsx::Fragment(fragment) => {
                children_containers(&fragment.children, &mut found, callbacks);
            }
        }
        Containers(found)
    }
}

/// The container expressions of a root, by node.
struct Containers<'r, 'a>(Vec<(NodeId, &'r Expression<'a>)>);

impl<'r, 'a> Containers<'r, 'a> {
    fn resolve(&self, expression: ExprRef, steps: &[Step]) -> Option<&'r Expression<'a>> {
        let mut found = self
            .0
            .iter()
            .find(|(node, _)| *node == expression.0)
            .map(|(_, expression)| *expression)?;
        for step in steps {
            found = match (step, found) {
                (Step::Test, Expression::ConditionalExpression(c)) => &c.test,
                (Step::Consequent, Expression::ConditionalExpression(c)) => &c.consequent,
                (Step::Alternate, Expression::ConditionalExpression(c)) => &c.alternate,
                (Step::Left, Expression::LogicalExpression(l)) => &l.left,
                (Step::Right, Expression::LogicalExpression(l)) => &l.right,
                (Step::Callee, Expression::CallExpression(call)) => &call.callee,
                (Step::Element(index), Expression::ArrayExpression(array)) => {
                    array.elements.get(*index as usize)?.as_expression()?
                }
                (Step::Unwrapped, Expression::ArrowFunctionExpression(arrow))
                    if arrow.params.items.is_empty() =>
                {
                    match (arrow.get_expression(), arrow.get_function_body()) {
                        (Some(body), _) => body,
                        (None, Some(body)) => match body.statements.as_slice() {
                            [Statement::ReturnStatement(ret)] if ret.argument.is_some() => {
                                ret.argument.as_ref()?
                            }
                            _ => found,
                        },
                        (None, None) => found,
                    }
                }
                (Step::Unwrapped, found) => found,
                _ => return None,
            };
        }
        Some(found)
    }
}

fn element_containers<'r, 'a>(
    element: &'r JSXElement<'a>,
    found: &mut Vec<(NodeId, &'r Expression<'a>)>,
    callbacks: &FxHashSet<NodeId>,
) {
    for attribute in &element.opening_element.attributes {
        match attribute {
            JSXAttributeItem::Attribute(attribute) => match &attribute.value {
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    if let Some(expression) = container.expression.as_expression() {
                        found.push((expression.node_id(), expression));
                    }
                }
                Some(JSXAttributeValue::Element(element)) => {
                    element_containers(element, found, callbacks);
                }
                Some(JSXAttributeValue::Fragment(fragment)) => {
                    children_containers(&fragment.children, found, callbacks);
                }
                Some(JSXAttributeValue::StringLiteral(_)) | None => {}
            },
            JSXAttributeItem::SpreadAttribute(spread) => {
                found.push((spread.argument.node_id(), &spread.argument));
            }
        }
    }
    children_containers(&element.children, found, callbacks);
}

fn children_containers<'r, 'a>(
    children: &'r [JSXChild<'a>],
    found: &mut Vec<(NodeId, &'r Expression<'a>)>,
    callbacks: &FxHashSet<NodeId>,
) {
    for child in children {
        match child {
            JSXChild::Element(element) => element_containers(element, found, callbacks),
            JSXChild::Fragment(fragment) => {
                children_containers(&fragment.children, found, callbacks);
            }
            JSXChild::ExpressionContainer(container) => {
                if let Some(expression) = container.expression.as_expression() {
                    found.push((expression.node_id(), expression));
                    // A `<Show>` callback lowers to its body, whose containers its consequent
                    // reads.
                    if !callbacks.is_empty()
                        && callbacks.contains(&expression.node_id())
                        && let Expression::ArrowFunctionExpression(arrow) =
                            expression.get_inner_expression()
                    {
                        match arrow.get_expression().map(Expression::get_inner_expression) {
                            Some(Expression::JSXElement(body)) => {
                                element_containers(body, found, callbacks);
                            }
                            Some(Expression::JSXFragment(body)) => {
                                children_containers(&body.children, found, callbacks);
                            }
                            _ => {}
                        }
                    }
                }
            }
            JSXChild::Spread(spread) => {
                found.push((spread.expression.node_id(), &spread.expression))
            }
            JSXChild::Text(_) => {}
        }
    }
}

struct State<'p, L: Lower> {
    plans: &'p Plans,
    /// Where each subtree that holds JSX ends: which nodes hold which roots.
    extents: &'p Extents,
    mode: Mode,
    /// The roots not lowered yet, by their JSX node (`Root::jsx`) and kind.
    pending_roots: std::collections::BTreeSet<(NodeId, u8)>,
    /// How many roots each root holds that are not lowered yet, itself included.
    pending_within: FxHashMap<RootKey, u32>,
    lowered: FxHashMap<RootKey, Rc<Lowered>>,
    /// Class property arrows whose JSX body was lowered with its setup into the arrow's body.
    arrow_bodies: FxHashMap<NodeId, RootKey>,
    marked: FxHashSet<FunctionKey>,
    /// SSR: the `this` capture arrows that took a module-level statement root's setup, which
    /// legacy's deferred walk walks as it meets them, never processing their statements.
    deferred_bodies: FxHashSet<usize>,
    order: Vec<RootKey>,
    /// The functions the transform walk is inside, innermost last.
    frames: Vec<Frame>,
    /// The capture made and not placed yet (an index into `captures`).
    pending: Option<usize>,
    captures: Vec<(Pending, Option<CapturePlacement>)>,
    /// The next function is a class method's.
    class_method: bool,
    /// SSR: the declarations a root's `this` capture arrow wraps a declarator of.
    wrapped_statements: FxHashSet<NodeId>,
    /// How many inline walks ([`Inline`]) are under way.
    inline: u32,
    captured_tags: Vec<RootKey>,
    error: Option<L::Error>,
    /// Lowering the roots legacy still lowers after an error: its walk has stopped, so their
    /// inline walks do nothing.
    after_error: bool,
}

/// One entry of a statement list as the deferred walk sees it at the list's end.
enum Item<'r, 'a> {
    /// A source statement (of a `var` declaration lowered with roots, the declarators from
    /// `first` on).
    Statement(&'r Statement<'a>, usize),
    /// Declarators `range` of a declaration, split off before a root's setup.
    Declarators(&'r VariableDeclaration<'a>, std::ops::Range<usize>),
    /// A generated statement of a root's shape, resolved against that root's containers.
    Generated(&'r Stmt),
    /// A generated `return` of a source expression (an inlined arrow's expression body).
    ReturnSource(&'r Expression<'a>),
    /// The hoisted setup of the root.
    Setup(Jsx<'r, 'a>),
}

impl<'p, L: Lower> State<'p, L> {
    /// Whether `key` or a root it holds is still to lower.
    fn holds_pending_root(&self, key: RootKey) -> bool {
        self.pending_within
            .get(&key)
            .is_some_and(|&pending| pending > 0)
    }

    /// The first root left unlowered whose parent's output still holds it (a part of an
    /// expression the output keeps, such as an extra element of a `[handler, data]` array, or
    /// one the traversal does not reach in legacy's order). A root in a source expression its
    /// parent's output leaves out entirely (an SSR handler) is one legacy never lowers either.
    fn unreached_root(&self, program: &Program<'_>) -> Option<Span> {
        // The nearest lowered root around each root left unlowered.
        let unreached: Vec<(&crate::Root, Option<RootKey>)> = self
            .plans
            .roots
            .iter()
            .filter(|(key, _)| !self.lowered.contains_key(key))
            .map(|(_, root)| {
                let mut holder = root.parent;
                while let Some(parent) = holder
                    && !self.lowered.contains_key(&parent)
                {
                    holder = self.plans.root(parent).parent;
                }
                (root, holder)
            })
            .collect();
        // What each of those writes, a part of an expression resolved to that part on its source
        // JSX (found by one walk; a lowered `<Show>` body's parts are taken whole).
        let mut held: FxHashMap<RootKey, Vec<(NodeId, NodeId)>> = FxHashMap::default();
        let mut sources = Vec::new();
        for (_, holder) in &unreached {
            let Some(holder) = *holder else { continue };
            if held.contains_key(&holder) {
                continue;
            }
            match holder {
                RootKey::Jsx(node) => {
                    held.insert(holder, Vec::new());
                    sources.push(node);
                }
                RootKey::ShowBody { .. } | RootKey::ShowCallbackBody { .. } => {
                    held.insert(holder, self.held_by(holder, None));
                }
            }
        }
        if !sources.is_empty() {
            let mut find = HeldBy {
                state: self,
                sources: &sources,
                held: &mut held,
            };
            find.visit_program(program);
        }
        unreached
            .into_iter()
            .filter(|(root, holder)| {
                // The outermost root left unlowered decides for the ones it holds.
                let Some(holder) = holder else { return true };
                held.get(holder).is_some_and(|held| {
                    held.iter()
                        .any(|(first, last)| *first <= root.jsx && root.jsx <= *last)
                })
            })
            .map(|(root, _)| root.span)
            .min_by_key(|span| span.start)
    }

    /// The source subtrees a lowered root's output writes.
    fn held_by(
        &self,
        key: RootKey,
        containers: Option<&Containers<'_, '_>>,
    ) -> Vec<(NodeId, NodeId)> {
        let mut held = Vec::new();
        if let Some(lowered) = self.lowered.get(&key) {
            for statement in &lowered.setup {
                self.stmt_held(statement, containers, &mut held);
            }
            self.out_held(&lowered.value, containers, &mut held);
        }
        held
    }

    /// Whether a root still to lower lies within `node`'s subtree (not a JSX node's).
    fn holds_pending(&self, node: NodeId) -> bool {
        // Most code holds no JSX at all.
        if self.pending_roots.is_empty() {
            return false;
        }
        let Some(last) = self.extents.of(node) else {
            return false;
        };
        self.pending_roots
            .range((node, 0)..=(last, u8::MAX))
            .next()
            .is_some()
    }

    fn fail(&mut self, error: L::Error) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    fn unsupported(&mut self, span: Span, reason: &'static str) {
        self.fail(Unsupported::new(span, reason).into());
    }

    /// Lowers `roots` after a compile error, as legacy goes on lowering a few roots once it has
    /// recorded one (its walk stops, so their inline walks do nothing): the last error is the
    /// one it reports, and a refusal stays one.
    fn lower_after_error<'r, 'a: 'r>(
        &mut self,
        lower: &mut L,
        roots: impl IntoIterator<Item = (Jsx<'r, 'a>, Placement)>,
    ) {
        let Some(mut error) = self.error.take() else {
            return;
        };
        if !error.is_refusal() {
            self.after_error = true;
            for (jsx, placement) in roots {
                self.lower_root(lower, jsx, placement);
                if let Some(next) = self.error.take() {
                    let refusal = next.is_refusal();
                    error = next;
                    if refusal {
                        break;
                    }
                }
            }
            self.after_error = false;
        }
        self.error = Some(error);
    }

    /// Places the pending capture, if there is one.
    fn place(&mut self, placement: CapturePlacement) {
        if let Some(index) = self.pending.take() {
            self.captures[index].1 = Some(placement);
        }
    }

    /// Enters a function the transform walk processes; returns the pending capture at entry.
    fn enter_function(&mut self, frame: Frame) -> Option<usize> {
        self.frames.push(frame);
        self.pending
    }

    /// Leaves a function: a capture made inside goes at its top (a class method's went before
    /// its statements).
    fn leave_function(&mut self, entry: Option<usize>, node: Option<NodeId>, span: Span) {
        let frame = self.frames.pop().expect("entered");
        if frame == Frame::ClassMethod || self.pending == entry {
            return;
        }
        match node {
            Some(node) => self.place(CapturePlacement::FunctionTop(node)),
            None => self.unsupported(span, "this captured in a generated function"),
        }
    }

    /// After a statement of a class method: its capture goes before it.
    fn after_statement(&mut self, statement: &Statement<'_>) {
        if self.frames.last() == Some(&Frame::ClassMethod) {
            self.place(CapturePlacement::BeforeStatement(statement.node_id()));
        }
    }

    /// Lowers a root, its setup in place (inside an arrow called at once), hoisted, or as the
    /// body of a class property arrow.
    fn lower_root(
        &mut self,
        lower: &mut L,
        jsx: Jsx<'_, '_>,
        placement: Placement,
    ) -> Option<Rc<Lowered>> {
        self.lower_key(lower, jsx.key(), Some(jsx), None, jsx.span(), placement)
    }

    /// Lowers `key` (whose JSX is `jsx`, for a source root), as [`State::lower_root`].
    fn lower_key(
        &mut self,
        lower: &mut L,
        key: RootKey,
        jsx: Option<Jsx<'_, '_>>,
        containers: Option<&Containers<'_, '_>>,
        span: Span,
        placement: Placement,
    ) -> Option<Rc<Lowered>> {
        if self.error.is_some() {
            return None;
        }
        if let Some(lowered) = self.lowered.get(&key) {
            return Some(lowered.clone());
        }
        if !self.plans.roots.contains_key(&key) {
            self.unsupported(span, "unplanned root");
            return None;
        }
        // A nested root lowered inline captures its own `this` tag too.
        let tag = self.inline > 0 && self.plans.this_tags.contains_key(&key);
        if tag {
            self.captured_tags.push(key);
        }
        if tag || self.plans.this_capturers.contains(&key) {
            // Its pre-pass replaces `this` before anything else is named: the pending capture,
            // or a new one.
            let index = match self.pending {
                Some(index) => index,
                None => {
                    let name = lower.capture_name();
                    self.captures.push((
                        Pending {
                            name,
                            roots: Vec::new(),
                        },
                        None,
                    ));
                    self.pending = Some(self.captures.len() - 1);
                    self.captures.len() - 1
                }
            };
            self.captures[index].0.roots.push(key);
        }
        // A root is lowered before the roots its emitter walks while laying it out.
        self.order.push(key);
        self.pending_roots.remove(&pending_key(self.plans, key));
        let mut holder = Some(key);
        while let Some(key) = holder {
            if let Some(pending) = self.pending_within.get_mut(&key) {
                *pending -= 1;
            }
            holder = self.plans.root(key).parent;
        }
        let shape = !self.plans.root(key).nested.is_empty();
        let lowered = if self.after_error {
            lower.lower(key, placement, shape, &mut Flat)
        } else {
            let mut inline = InlineWalk {
                state: self,
                jsx,
                containers,
                own: None,
            };
            lower.lower(key, placement, shape, &mut inline)
        };
        let shape = match lowered {
            Ok(shape) => shape,
            Err(error) => {
                self.fail(error);
                return None;
            }
        };
        // A class property arrow's root takes the capture at once; any other root, with no
        // function around it, wraps its value in it. A root lowered inline, in the middle of its
        // parent, leaves it to the parent.
        let inline = self.inline > 0;
        let wrapped = self.pending.is_some()
            && self.frames.is_empty()
            && !inline
            && matches!(placement, Placement::InPlace | Placement::Hoisted);
        // SSR: the capture's arrow around a declarator's root at module level is a function body
        // legacy's walk enters before the statement's setup is placed, which then takes the
        // setup of the statement's other declarators, before or after it.
        if self.mode == Mode::Ssr
            && let crate::RootSite::VarInit { statement, .. } = self.plans.root(key).site
        {
            let stolen = if wrapped {
                // An earlier declarator's capture arrow takes this root's setup too.
                let after_wrapped = !self.wrapped_statements.insert(statement);
                (after_wrapped && !shape.setup.is_empty())
                    || self.plans.roots.iter().any(|(other, root)| {
                        matches!(root.site, crate::RootSite::VarInit { statement: s, .. }
                            if s == statement)
                            && self
                                .lowered
                                .get(other)
                                .is_some_and(|lowered| !lowered.setup.is_empty())
                    })
            } else {
                !shape.setup.is_empty() && self.wrapped_statements.contains(&statement)
            };
            if stolen {
                self.unsupported(span, "SSR setup a function body takes");
                return None;
            }
        }
        match placement {
            Placement::ArrowBody => self.place(CapturePlacement::ArrowField(key)),
            Placement::InPlace | Placement::Hoisted if self.frames.is_empty() && !inline => {
                self.place(CapturePlacement::Wrap(key));
            }
            Placement::InPlace | Placement::Hoisted => {}
        }
        let took_setup = matches!(placement, Placement::Hoisted)
            && wrapped
            && self.mode == Mode::Ssr
            && !shape.setup.is_empty();
        let lowered = Rc::new(match placement {
            // SSR: the capture's arrow is the first function body the deferred walk enters
            // after the statement, which takes the setup (lowering its JSX in place there).
            Placement::Hoisted if took_setup => {
                let mut statements = shape.setup;
                statements.push(Stmt::Return(shape.value));
                Lowered {
                    setup: Vec::new(),
                    value: Out::Function(Body::Statements(statements)),
                }
            }
            Placement::Hoisted => Lowered {
                setup: shape.setup,
                value: capture_arrow(shape.value, wrapped),
            },
            Placement::InPlace => Lowered {
                setup: Vec::new(),
                value: capture_arrow(shape.in_place(self.mode), wrapped),
            },
            Placement::ArrowBody => {
                let mut body = shape.setup;
                body.push(Stmt::Return(shape.value));
                Lowered {
                    setup: body,
                    value: Out::none(),
                }
            }
        });
        // Legacy lowers a root that is another root's value as written (a fragment's or a
        // `<Show>` body's one child) in a later pass, out of this order (SSR's splicer would
        // leave it raw too, under the escape it writes around a value).
        let mut value = &lowered.value;
        while self.mode == Mode::Ssr
            && let Out::Seq(items) = value
            && let [only] = items.as_slice()
        {
            value = only;
        }
        if let Out::Source(expression, steps) = value
            && (self.mode == Mode::Ssr || !matches!(key, RootKey::Jsx(_)))
        {
            let resolved = match (containers, jsx) {
                (Some(containers), _) => containers
                    .resolve(*expression, steps)
                    .is_some_and(|e| Jsx::of(e).is_some()),
                (None, Some(jsx)) => jsx
                    .containers(&self.plans.show_callbacks)
                    .resolve(*expression, steps)
                    .is_some_and(|e| Jsx::of(e).is_some()),
                (None, None) => false,
            };
            if resolved {
                self.unsupported(span, "a root whose value is a root as written");
                return None;
            }
        }
        if took_setup && let Out::Function(body) = &lowered.value {
            self.deferred_bodies
                .insert(std::ptr::from_ref(body) as usize);
        }
        self.lowered.insert(key, lowered.clone());
        Some(lowered)
    }

    /// The source subtrees `out` writes, a part resolved where the containers can.
    fn out_held(
        &self,
        out: &Out,
        containers: Option<&Containers<'_, '_>>,
        held: &mut Vec<(NodeId, NodeId)>,
    ) {
        let mut push = |node: NodeId| held.push((node, self.extents.of(node).unwrap_or(node)));
        match out {
            Out::Source(expression, steps) | Out::Clone(expression, steps) => {
                let resolved = if steps.is_empty() {
                    None
                } else {
                    containers
                        .and_then(|containers| containers.resolve(*expression, steps))
                        .map(|expression| expression.node_id())
                };
                push(resolved.unwrap_or(expression.0));
            }
            Out::Function(Body::Expression(value)) => self.out_held(value, containers, held),
            Out::Function(Body::Statements(statements)) => {
                for statement in statements {
                    self.stmt_held(statement, containers, held);
                }
            }
            Out::Function(Body::Inlined(call)) => push(call.0),
            Out::Seq(items) => {
                for item in items {
                    self.out_held(item, containers, held);
                }
            }
            Out::Root(_) => {}
        }
    }

    fn stmt_held(
        &self,
        statement: &Stmt,
        containers: Option<&Containers<'_, '_>>,
        held: &mut Vec<(NodeId, NodeId)>,
    ) {
        match statement {
            Stmt::Return(out) | Stmt::Var(out) | Stmt::Expression(out) => {
                self.out_held(out, containers, held);
            }
        }
    }

    /// A root met by a walk outside a statement position: lowered in place if it is not yet,
    /// and its replacement walked by the deferred walk.
    ///
    /// A root lowered before (inline, while its parent was laid out) is code by now: the
    /// transform walk goes through its output too.
    fn at_root(&mut self, lower: &mut L, jsx: Jsx<'_, '_>, deferred: bool) {
        let before = self.lowered.contains_key(&jsx.key());
        let Some(lowered) = self.lower_root(lower, jsx, Placement::InPlace) else {
            return;
        };
        if (deferred || before) && self.holds_pending_root(jsx.key()) {
            let containers = jsx.containers(&self.plans.show_callbacks);
            self.walk_out(lower, &lowered.value, &containers, deferred);
        }
    }

    fn walk_expression(&mut self, lower: &mut L, expression: &Expression<'_>, deferred: bool) {
        Walker {
            state: self,
            lower,
            deferred,
        }
        .visit_expression(expression);
    }

    fn walk_statement(&mut self, lower: &mut L, statement: &Statement<'_>, deferred: bool) {
        Walker {
            state: self,
            lower,
            deferred,
        }
        .visit_statement(statement);
    }

    /// Walks a generated node of a root's output.
    fn walk_out(
        &mut self,
        lower: &mut L,
        out: &Out,
        containers: &Containers<'_, '_>,
        deferred: bool,
    ) {
        if self.error.is_some() {
            return;
        }
        match out {
            Out::Source(expression, steps) => match containers.resolve(*expression, steps) {
                Some(expression) => self.walk_expression(lower, expression, deferred),
                None => self.unsupported(Span::default(), "output shape mismatch"),
            },
            Out::Clone(expression, steps) => {
                // Legacy lowers a copy of raw JSX as a root of its own.
                if let Some(expression) = containers.resolve(*expression, steps)
                    && contains_jsx(expression)
                {
                    self.unsupported(expression.span(), "JSX in a copied expression");
                }
            }
            Out::Function(body) => {
                let key = FunctionKey::Generated(std::ptr::from_ref(body) as usize);
                if !self.marked.contains(&key) {
                    let entry = self.enter_function(Frame::Generated);
                    match body {
                        Body::Statements(statements)
                            if self
                                .deferred_bodies
                                .contains(&(std::ptr::from_ref(body) as usize)) =>
                        {
                            for statement in statements {
                                self.walk_stmt(lower, statement, containers, true);
                            }
                        }
                        Body::Statements(_) | Body::Expression(_) | Body::Inlined(_) => {
                            self.function_body(lower, body, containers);
                        }
                    }
                    self.leave_function(entry, None, Span::default());
                    self.marked.insert(key);
                }
            }
            Out::Seq(items) => {
                for item in items {
                    self.walk_out(lower, item, containers, deferred);
                }
            }
            Out::Root(key) => {
                let span = self.plans.root(*key).span;
                let before = self.lowered.contains_key(key);
                let Some(lowered) = self.lower_key(
                    lower,
                    *key,
                    None,
                    Some(containers),
                    span,
                    Placement::InPlace,
                ) else {
                    return;
                };
                if (deferred || before) && self.holds_pending_root(*key) {
                    self.walk_out(lower, &lowered.value, containers, deferred);
                }
            }
        }
    }

    fn walk_stmt(
        &mut self,
        lower: &mut L,
        statement: &Stmt,
        containers: &Containers<'_, '_>,
        deferred: bool,
    ) {
        match statement {
            Stmt::Return(out) | Stmt::Var(out) | Stmt::Expression(out) => {
                self.walk_out(lower, out, containers, deferred);
            }
        }
    }

    /// The transform walk of a generated function.
    fn function_body(&mut self, lower: &mut L, body: &Body, containers: &Containers<'_, '_>) {
        match body {
            Body::Statements(statements) => {
                let items = statements.iter().map(Item::Generated).collect();
                self.process(lower, items, containers);
            }
            Body::Expression(value) => {
                self.walk_out(lower, value, containers, false);
                self.walk_out(lower, value, containers, true);
            }
            Body::Inlined(call) => {
                let arrow = match containers.resolve(*call, &[Step::Callee]) {
                    Some(Expression::ArrowFunctionExpression(arrow)) => arrow,
                    _ => return self.unsupported(Span::default(), "output shape mismatch"),
                };
                match (arrow.get_expression(), arrow.get_function_body()) {
                    (Some(expression), _) => {
                        self.process(lower, vec![Item::ReturnSource(expression)], containers);
                    }
                    (None, Some(body)) => self.process_source(lower, &body.statements),
                    (None, None) => {}
                }
            }
        }
    }

    /// `process_statements` over a source statement list.
    fn process_source<'r, 'a>(&mut self, lower: &mut L, statements: &'r [Statement<'a>]) {
        let items = statements.iter().map(|s| Item::Statement(s, 0)).collect();
        self.process(lower, items, &Containers(Vec::new()));
    }

    /// `process_statements`: each statement lowered by the transform walk and followed by the
    /// deferred walk, then the deferred walk over the whole list with the hoisted setup.
    fn process<'r, 'a>(
        &mut self,
        lower: &mut L,
        statements: Vec<Item<'r, 'a>>,
        containers: &Containers<'r, 'a>,
    ) {
        let mut list: Vec<Item<'r, 'a>> = Vec::with_capacity(statements.len());
        for item in statements {
            if self.error.is_some() {
                return;
            }
            match item {
                Item::Statement(statement, _) => self.source_statement(lower, statement, &mut list),
                Item::Generated(statement) => {
                    self.generated_statement(lower, statement, containers, &mut list);
                }
                Item::ReturnSource(expression) => {
                    self.returned(lower, expression, &mut list, || {
                        Item::ReturnSource(expression)
                    });
                }
                Item::Declarators(..) | Item::Setup(_) => unreachable!("not a list entry"),
            }
        }
        let pending = self.pending;
        for item in &list {
            if self.error.is_some() {
                return;
            }
            match item {
                Item::Statement(statement, first) => {
                    self.deferred_statement(lower, statement, *first);
                }
                Item::Declarators(declaration, range) => {
                    for declarator in &declaration.declarations[range.clone()] {
                        self.deferred_declarator(lower, declarator);
                    }
                }
                Item::Generated(statement) => self.deferred_generated(lower, statement, containers),
                Item::ReturnSource(expression) => self.deferred_returned(lower, expression),
                Item::Setup(jsx) => {
                    if !self.holds_pending_root(jsx.key()) {
                        continue;
                    }
                    let lowered = self.lowered[&jsx.key()].clone();
                    let root_containers = jsx.containers(&self.plans.show_callbacks);
                    for statement in &lowered.setup {
                        self.walk_stmt(lower, statement, &root_containers, true);
                    }
                }
            }
        }
        // Legacy places a class method's capture only after a statement.
        if self.pending != pending && self.frames.last() == Some(&Frame::ClassMethod) {
            self.unsupported(
                Span::default(),
                "this captured at the end of a class method list",
            );
        }
    }

    /// A source statement: a `var` initializer or `return` that is a root lowers with its setup
    /// hoisted; anything else is walked.
    fn source_statement<'r, 'a>(
        &mut self,
        lower: &mut L,
        statement: &'r Statement<'a>,
        list: &mut Vec<Item<'r, 'a>>,
    ) {
        if let Some(declaration) = jsx_declaration(statement) {
            // The universal transform leaves a root under TypeScript wrappers beside a bare one
            // to the statement's deferred walk (or the list's, split off before a setup).
            let leave_wrapped = self.mode == Mode::Universal
                && declaration.declarations.iter().any(|declarator| {
                    declarator
                        .init
                        .as_ref()
                        .is_some_and(|init| Jsx::of(init).is_some())
                });
            let mut first = 0;
            for (index, declarator) in declaration.declarations.iter().enumerate() {
                let Some(init) = &declarator.init else {
                    continue;
                };
                match Jsx::of(init) {
                    None if leave_wrapped && Jsx::of(init.get_inner_expression()).is_some() => {}
                    Some(jsx) => {
                        let Some(lowered) = self.lower_root(lower, jsx, Placement::Hoisted) else {
                            // Legacy's DOM and universal transforms record the error and still
                            // lower the declaration's later bare roots.
                            if self.mode != Mode::Ssr {
                                let rest = declaration.declarations[index + 1..]
                                    .iter()
                                    .filter_map(|declarator| declarator.init.as_ref())
                                    .filter_map(Jsx::of)
                                    .map(|jsx| (jsx, Placement::Hoisted));
                                self.lower_after_error(lower, rest);
                            }
                            return;
                        };
                        if !lowered.setup.is_empty() {
                            // Setup may read the declarators before it, which split off first.
                            if index > first {
                                list.push(Item::Declarators(declaration, first..index));
                                first = index;
                            }
                            list.push(Item::Setup(jsx));
                        }
                    }
                    None => {
                        self.walk_expression(lower, init, false);
                        // A root in any other initializer fails the same way.
                        if self.error.is_some() {
                            if self.mode != Mode::Ssr {
                                let rest = declaration.declarations[index + 1..]
                                    .iter()
                                    .filter_map(|declarator| declarator.init.as_ref())
                                    .filter_map(Jsx::of)
                                    .map(|jsx| (jsx, Placement::Hoisted));
                                self.lower_after_error(lower, rest);
                            }
                            return;
                        }
                    }
                }
            }
            self.deferred_statement(lower, statement, first);
            self.after_statement(statement);
            list.push(Item::Statement(statement, first));
            return;
        }
        if let Statement::ReturnStatement(ret) = statement
            && let Some(argument) = &ret.argument
            && Jsx::of(argument).is_some()
        {
            self.returned(lower, argument, list, || Item::Statement(statement, 0));
            self.after_statement(statement);
            return;
        }
        self.walk_statement(lower, statement, false);
        self.deferred_statement(lower, statement, 0);
        self.after_statement(statement);
        list.push(Item::Statement(statement, 0));
    }

    /// `return value`: a root lowers with its setup hoisted, anything else is walked.
    fn returned<'r, 'a>(
        &mut self,
        lower: &mut L,
        value: &'r Expression<'a>,
        list: &mut Vec<Item<'r, 'a>>,
        item: impl FnOnce() -> Item<'r, 'a>,
    ) {
        match Jsx::of(value) {
            Some(jsx) => {
                let Some(lowered) = self.lower_root(lower, jsx, Placement::Hoisted) else {
                    return;
                };
                if !lowered.setup.is_empty() {
                    list.push(Item::Setup(jsx));
                }
            }
            None => self.walk_expression(lower, value, false),
        }
        self.deferred_returned(lower, value);
        list.push(item());
    }

    fn deferred_returned(&mut self, lower: &mut L, value: &Expression<'_>) {
        match Jsx::of(value) {
            Some(jsx) => self.deferred_root_value(lower, jsx),
            None => self.walk_expression(lower, value, true),
        }
    }

    /// The deferred walk over a root lowered with its setup hoisted: its value.
    fn deferred_root_value(&mut self, lower: &mut L, jsx: Jsx<'_, '_>) {
        if !self.holds_pending_root(jsx.key()) {
            return;
        }
        let lowered = self.lowered[&jsx.key()].clone();
        let containers = jsx.containers(&self.plans.show_callbacks);
        self.walk_out(lower, &lowered.value, &containers, true);
    }

    /// The deferred walk over a source statement (of a declaration lowered with roots, the
    /// declarators from `first` on).
    fn deferred_statement(&mut self, lower: &mut L, statement: &Statement<'_>, first: usize) {
        if let Some(declaration) = jsx_declaration(statement) {
            for declarator in &declaration.declarations[first..] {
                self.deferred_declarator(lower, declarator);
            }
            return;
        }
        if let Statement::ReturnStatement(ret) = statement
            && let Some(argument) = &ret.argument
            && let Some(jsx) = Jsx::of(argument)
        {
            return self.deferred_root_value(lower, jsx);
        }
        self.walk_statement(lower, statement, true);
    }

    fn deferred_declarator(&mut self, lower: &mut L, declarator: &VariableDeclarator<'_>) {
        Walker {
            state: self,
            lower,
            deferred: true,
        }
        .visit_binding_pattern(&declarator.id);
        if let Some(init) = &declarator.init {
            match Jsx::of(init) {
                Some(jsx) => self.deferred_root_value(lower, jsx),
                None => self.walk_expression(lower, init, true),
            }
        }
    }

    /// A generated statement of a function body: a `return` of a root lowers with its setup
    /// hoisted into the body.
    fn generated_statement<'r, 'a>(
        &mut self,
        lower: &mut L,
        statement: &'r Stmt,
        containers: &Containers<'r, 'a>,
        list: &mut Vec<Item<'r, 'a>>,
    ) {
        match statement {
            Stmt::Return(out) => {
                if let Some(value) = direct_source(out, containers) {
                    return self.returned(lower, value, list, || Item::Generated(statement));
                }
            }
            // SSR walks a generated declaration (a hole's temp) as an expression: its JSX
            // lowers in place.
            Stmt::Var(out) if self.mode == Mode::Dom => {
                if let Some(value) = direct_source(out, containers)
                    && Jsx::of(value.get_inner_expression()).is_some()
                {
                    return self.unsupported(value.span(), "JSX in a generated declaration");
                }
            }
            Stmt::Var(_) => {}
            Stmt::Expression(_) => {}
        }
        self.walk_stmt(lower, statement, containers, false);
        self.deferred_generated(lower, statement, containers);
        list.push(Item::Generated(statement));
    }

    fn deferred_generated(
        &mut self,
        lower: &mut L,
        statement: &Stmt,
        containers: &Containers<'_, '_>,
    ) {
        if let Stmt::Return(out) = statement
            && let Some(value) = direct_source(out, containers)
        {
            return self.deferred_returned(lower, value);
        }
        self.walk_stmt(lower, statement, containers, true);
    }

    /// A class property's value (`lower_class_field_value`): a root lowers in place, an arrow's
    /// root body with its setup in the arrow's body (in place in universal output); anything
    /// else is walked. SSR walks any
    /// expression body of an arrow there, as the arrow's body, and never its parameters; a
    /// block body it leaves for the deferred walk.
    fn class_field(&mut self, lower: &mut L, value: &Expression<'_>) {
        // Legacy's DOM transform lowers a class property's root whatever it recorded before.
        if self.error.is_some() {
            if self.mode == Mode::Dom {
                let root = match value {
                    Expression::ArrowFunctionExpression(arrow) => match arrow.get_expression() {
                        Some(Expression::JSXElement(element)) => {
                            Some((Jsx::Element(element), Placement::ArrowBody))
                        }
                        _ => None,
                    },
                    value => Jsx::of(value).map(|jsx| (jsx, Placement::InPlace)),
                };
                self.lower_after_error(lower, root);
            }
            return;
        }
        if let Some(jsx) = Jsx::of(value) {
            self.lower_root(lower, jsx, Placement::InPlace);
            return;
        }
        // The universal transform walks any other value at the field, an arrow as any arrow.
        if self.mode == Mode::Universal {
            return self.walk_expression(lower, value, false);
        }
        if let Expression::ArrowFunctionExpression(arrow) = value
            && self.mode == Mode::Ssr
        {
            // A block body waits for the deferred walk after the class.
            if let Some(body) = arrow.get_expression() {
                let entry = self.enter_function(Frame::Function);
                self.walk_expression(lower, body, false);
                self.leave_function(entry, Some(arrow.node_id()), arrow.span);
                self.marked.insert(FunctionKey::Source(arrow.node_id()));
            }
            return;
        }
        if let Expression::ArrowFunctionExpression(arrow) = value
            && let Some(body) = arrow.get_expression()
        {
            if let Expression::JSXElement(element) = body {
                let jsx = Jsx::Element(element);
                if self.lower_root(lower, jsx, Placement::ArrowBody).is_some() {
                    self.arrow_bodies.insert(arrow.node_id(), jsx.key());
                }
            }
            // Any other expression body waits for the deferred walk after the class.
            return;
        }
        self.walk_expression(lower, value, false);
    }

    /// The transform walk of a class property arrow whose body is a root and its setup.
    fn arrow_body(&mut self, lower: &mut L, key: RootKey, arrow: &ArrowFunctionExpression<'_>) {
        let lowered = self.lowered[&key].clone();
        let Some(Expression::JSXElement(element)) = arrow.get_expression() else {
            unreachable!("recorded for a JSX body");
        };
        let containers = Jsx::Element(element).containers(&self.plans.show_callbacks);
        let items = lowered.setup.iter().map(Item::Generated).collect();
        self.process(lower, items, &containers);
    }
}

/// A root's value inside the capture's arrow called in place (`(() => { const _self$ = this;
/// return value; })()`), when it wraps one: legacy's deferred walk enters that arrow as a
/// function its transform walk processes.
fn capture_arrow(value: Out, wrapped: bool) -> Out {
    if wrapped {
        Out::Function(Body::Statements(vec![Stmt::Return(value)]))
    } else {
        value
    }
}

/// How many roots each root holds, itself included.
fn pending_within(plans: &Plans) -> FxHashMap<RootKey, u32> {
    let mut within = FxHashMap::with_capacity_and_hasher(plans.roots.len(), Default::default());
    for (&key, root) in &plans.roots {
        *within.entry(key).or_default() += 1;
        let mut holder = root.parent;
        while let Some(parent) = holder {
            *within.entry(parent).or_default() += 1;
            holder = plans.root(parent).parent;
        }
    }
    within
}

fn pending_key(plans: &Plans, key: RootKey) -> (NodeId, u8) {
    let kind = match key {
        RootKey::Jsx(_) => 0,
        RootKey::ShowBody { .. } => 1,
        RootKey::ShowCallbackBody { .. } => 2,
    };
    (plans.root(key).jsx, kind)
}

/// The declaration of a statement whose initializers include JSX (through TypeScript wrappers):
/// the transform lowers its JSX declarators with their setup hoisted.
fn jsx_declaration<'r, 'a>(statement: &'r Statement<'a>) -> Option<&'r VariableDeclaration<'a>> {
    let declaration = match statement {
        Statement::VariableDeclaration(declaration) => declaration,
        Statement::ExportDeclaration(export) => match &export.declaration {
            Declaration::VariableDeclaration(declaration) => declaration,
            _ => return None,
        },
        _ => return None,
    };
    declaration
        .declarations
        .iter()
        .any(|declarator| {
            declarator.init.as_ref().is_some_and(|init| {
                matches!(
                    init.get_inner_expression(),
                    Expression::JSXElement(_) | Expression::JSXFragment(_)
                )
            })
        })
        .then_some(&**declaration)
}

/// The source expression a generated node is, when it is one as written.
fn direct_source<'r, 'a>(out: &Out, containers: &Containers<'r, 'a>) -> Option<&'r Expression<'a>> {
    match out {
        Out::Source(expression, steps) => containers.resolve(*expression, steps),
        Out::Clone(..) | Out::Function(_) | Out::Seq(_) | Out::Root(_) => None,
    }
}

/// Whether a property key holds a function.
fn contains_function(key: &PropertyKey<'_>) -> bool {
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn visit_function(&mut self, _: &Function<'a>, _: ScopeFlags) {
            self.0 = true;
        }
        fn visit_arrow_function_expression(&mut self, _: &ArrowFunctionExpression<'a>) {
            self.0 = true;
        }
    }
    let mut find = Find(false);
    find.visit_property_key(key);
    find.0
}

fn contains_jsx(expression: &Expression<'_>) -> bool {
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn visit_jsx_element(&mut self, _: &JSXElement<'a>) {
            self.0 = true;
        }
        fn visit_jsx_fragment(&mut self, _: &JSXFragment<'a>) {
            self.0 = true;
        }
    }
    let mut find = Find(false);
    find.visit_expression(expression);
    find.0
}

/// One of the two walks over source code.
struct Walker<'s, 'p, L: Lower> {
    state: &'s mut State<'p, L>,
    lower: &'s mut L,
    /// The deferred walk (else the transform walk).
    deferred: bool,
}

impl<'a, L: Lower> Visit<'a> for Walker<'_, '_, L> {
    fn visit_statement(&mut self, statement: &Statement<'a>) {
        if self.state.holds_pending(statement.node_id()) {
            walk::walk_statement(self, statement);
        }
    }

    fn visit_statements(&mut self, statements: &oxc_allocator::Vec<'a, Statement<'a>>) {
        if self.deferred {
            walk::walk_statements(self, statements);
        } else {
            self.state.process_source(self.lower, statements);
        }
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        if self.state.error.is_some() {
            return;
        }
        if let Some(jsx) = Jsx::of(expression) {
            if self.state.holds_pending_root(jsx.key()) {
                self.state.at_root(self.lower, jsx, self.deferred);
            }
            return;
        }
        if !self.state.holds_pending(expression.node_id()) {
            return;
        }
        if self.deferred {
            let key = match expression {
                Expression::FunctionExpression(function) => function.node_id(),
                Expression::ArrowFunctionExpression(arrow) => arrow.node_id(),
                _ => return walk::walk_expression(self, expression),
            };
            // A function the transform walk has processed holds nothing raw.
            if !self.state.marked.contains(&FunctionKey::Source(key)) {
                self.state.walk_expression(self.lower, expression, false);
            }
            return;
        }
        walk::walk_expression(self, expression);
    }

    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        if self.deferred {
            return walk::walk_function(self, function, flags);
        }
        let frame = if std::mem::take(&mut self.state.class_method) {
            Frame::ClassMethod
        } else {
            Frame::Function
        };
        let entry = self.state.enter_function(frame);
        walk::walk_function(self, function, flags);
        self.state
            .leave_function(entry, Some(function.node_id()), function.span);
        self.state
            .marked
            .insert(FunctionKey::Source(function.node_id()));
    }

    fn visit_method_definition(&mut self, method: &MethodDefinition<'a>) {
        // Babel's `ClassMethod`: a capture made in it goes before the statement. A private
        // method is a function like any other.
        if !self.deferred && !matches!(method.key, PropertyKey::PrivateIdentifier(_)) {
            if method.key.is_computed() && contains_function(&method.key) {
                return self
                    .state
                    .unsupported(method.span, "function in a computed method key");
            }
            self.state.class_method = true;
        }
        walk::walk_method_definition(self, method);
        self.state.class_method = false;
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        if self.deferred {
            return walk::walk_arrow_function_expression(self, arrow);
        }
        let entry = self.state.enter_function(Frame::Function);
        if let Some(&key) = self.state.arrow_bodies.get(&arrow.node_id()) {
            self.visit_formal_parameters(&arrow.params);
            self.state.arrow_body(self.lower, key, arrow);
        } else {
            walk::walk_arrow_function_expression(self, arrow);
            if let Some(body) = arrow.get_expression() {
                self.state.walk_expression(self.lower, body, true);
            }
        }
        self.state
            .leave_function(entry, Some(arrow.node_id()), arrow.span);
        self.state
            .marked
            .insert(FunctionKey::Source(arrow.node_id()));
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        if self.deferred {
            return walk::walk_property_definition(self, property);
        }
        // The transform lowers the value on its own; the key and decorators wait for the
        // deferred walk.
        if let Some(value) = &property.value {
            self.state.class_field(self.lower, value);
        }
    }
}

/// Finds the source roots [`State::unreached_root`] asks about and records what each writes.
struct HeldBy<'s, 'p, L: Lower> {
    state: &'s State<'p, L>,
    sources: &'s [NodeId],
    held: &'s mut FxHashMap<RootKey, Vec<(NodeId, NodeId)>>,
}

impl<L: Lower> HeldBy<'_, '_, L> {
    fn found(&mut self, jsx: Jsx<'_, '_>) {
        let key = jsx.key();
        if let RootKey::Jsx(node) = key
            && self.sources.contains(&node)
        {
            let containers = jsx.containers(&self.state.plans.show_callbacks);
            let held = self.state.held_by(key, Some(&containers));
            self.held.insert(key, held);
        }
    }
}

impl<'a, L: Lower> Visit<'a> for HeldBy<'_, '_, L> {
    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.found(Jsx::Element(element));
        walk::walk_jsx_element(self, element);
    }
    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        self.found(Jsx::Fragment(fragment));
        walk::walk_jsx_fragment(self, fragment);
    }
}
