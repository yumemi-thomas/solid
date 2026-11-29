//! What a name inside a JSX root is bound to *when the JSX transform reaches the root*: whether
//! it is a constant, a function, a namespace import, and the string, number or boolean it holds.
//!
//! The answer depends on position and on the output mode, because the legacy transform learns
//! bindings as it walks (`shared/bindings.rs`): a declaration counts only once its statement was
//! collected (after the statement in DOM, before it in SSR), it is forgotten when the statement
//! list that holds it ends (`var`s move to the enclosing list instead, until a function ends), a
//! redeclaration in the same list merges into the earlier binding, and the last binding learned
//! wins. A name with no binding at all reads the module's top-level `const` of that name,
//! wherever it is declared. Only some declarations are learned: `var`/`let`/`const` statements
//! and function declarations directly in a statement list, imports, and function parameters;
//! never `for` heads, `catch` parameters, classes, enums or function-expression names.
//!
//! Computed on the untouched tree with oxc's scoping and the order of statements:
//!
//! - Which declarations a name can mean comes from scoping: the symbol of that name in each
//!   scope enclosing the reference. Every learned declaration of a symbol is recorded with the
//!   moment it is learned and the statement list that holds it.
//! - Which of them the transform holds at the reference comes from order. One walk numbers the
//!   moments the transform learns a declaration, leaves a statement list and reaches a JSX
//!   root, in its own order (document order). The state at a root is replayed per candidate
//!   symbol from those moments: a symbol has few declarations, so this is a handful of steps,
//!   not a scope stack.
//!
//! Two shapes this does not model answer [`Visible::Unknown`]: a `var` declared directly in a
//! TypeScript namespace body (legacy lets it escape the namespace; scoping does not), and a
//! binding whose declaration statement also has a later declarator initialized with a JSX
//! element (legacy splits the earlier declarators off when that element needs setup code, and
//! never learns them).

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_syntax::{node::NodeId, scope::ScopeFlags, symbol::SymbolId};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::static_value::{Resolve, StaticValue, static_expression};

/// When a statement's declarations are learned relative to the JSX inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollectAt {
    /// After the statement (DOM and universal): `const a = "x", b = <p>{a}</p>` does not see `a`.
    #[default]
    StatementEnd,
    /// Before the statement (SSR).
    StatementStart,
}

/// What a binding the transform holds is known to be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BindingFacts {
    /// `const`, or an import.
    pub is_const: bool,
    /// A function declaration, or a variable initialized with a function or arrow.
    pub is_function: bool,
    /// The local of `import * as name`.
    pub namespace_import: bool,
    /// The string or number its initializer folds to, unless the name is ever reassigned.
    pub value: Option<StaticValue>,
    /// Its initializer when that is a boolean literal, unless the name is ever reassigned.
    pub flag: Option<bool>,
}

/// A top-level `const` the transform falls back to when it holds no binding for a name.
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleConstant {
    pub value: Option<StaticValue>,
    pub flag: Option<bool>,
}

/// The binding visible at one reference.
#[derive(Clone, Debug, PartialEq)]
pub enum Visible {
    Binding(BindingFacts),
    /// No binding: the module constant of that name, if there is one.
    Unbound(Option<ModuleConstant>),
    /// Legacy's answer depends on a shape this fact does not model (see the module docs).
    Unknown,
}

impl Visible {
    pub fn value(&self) -> Option<&StaticValue> {
        match self {
            Visible::Binding(facts) => facts.value.as_ref(),
            Visible::Unbound(constant) => constant.as_ref().and_then(|c| c.value.as_ref()),
            Visible::Unknown => None,
        }
    }

    pub fn flag(&self) -> Option<bool> {
        match self {
            Visible::Binding(facts) => facts.flag,
            Visible::Unbound(constant) => constant.as_ref().and_then(|c| c.flag),
            Visible::Unknown => None,
        }
    }

    /// `is_const`, `is_function` and `namespace_import` have no module-constant fallback.
    pub fn binding(&self) -> Option<&BindingFacts> {
        match self {
            Visible::Binding(facts) => Some(facts),
            Visible::Unbound(_) | Visible::Unknown => None,
        }
    }
}

/// The binding visible at every identifier the JSX transform may evaluate: the identifiers of
/// each JSX root's attribute values and children, reached through the operators static
/// evaluation looks through (never into functions or nested JSX, which are roots of their own).
///
/// A root nested in another root's expressions is lowered later than its place in the source:
/// with its parent's statement, or at the end of the statement list that holds a parent whose
/// setup is hoisted before its statement (a `var` initializer or a `return`), once the list's
/// later statements were learned. Its identifiers are answered as the source order sees them,
/// which is what the transform sees unless a binding of that name is learned later in one of
/// those lists: then the answer is [`Visible::Unknown`].
#[derive(Debug, Default)]
pub struct StaticValues {
    visible: FxHashMap<NodeId, Visible>,
}

impl StaticValues {
    pub fn get(&self, reference: NodeId) -> Option<&Visible> {
        self.visible.get(&reference)
    }

    pub fn len(&self) -> usize {
        self.visible.len()
    }

    pub fn is_empty(&self) -> bool {
        self.visible.is_empty()
    }
}

pub(crate) fn analyze(
    program: &Program<'_>,
    scoping: &Scoping,
    reassigned: &FxHashSet<String>,
    collect_at: CollectAt,
    shows: Option<&crate::ShowFacts>,
) -> StaticValues {
    let constants = module_constants(program, reassigned);
    let mut collector = Collector {
        scoping,
        collect_at,
        reassigned,
        constants: &constants,
        frames: Vec::new(),
        frame: FrameId(0),
        tick: 0,
        declarations: FxHashMap::default(),
        escaping: FxHashSet::default(),
        jsx: Vec::new(),
        containers: 0,
        statement_roots: FxHashMap::default(),
        roots: Vec::new(),
        nested: Vec::new(),
        shows,
        namespace_list: false,
        visible: FxHashMap::default(),
    };
    collector.visit_program(program);
    collector.resolve_nested();
    StaticValues {
        visible: collector.visible,
    }
}

/// The top-level `const`s whose initializer folds, in source order (an initializer may read an
/// earlier one), skipping destructuring and names reassigned anywhere.
fn module_constants(
    program: &Program<'_>,
    reassigned: &FxHashSet<String>,
) -> FxHashMap<String, ModuleConstant> {
    struct Constants<'c>(&'c FxHashMap<String, ModuleConstant>);
    impl Resolve for Constants<'_> {
        fn value(&self, identifier: &IdentifierReference<'_>) -> Option<StaticValue> {
            self.0.get(identifier.name.as_str())?.value.clone()
        }
        fn flag(&self, identifier: &IdentifierReference<'_>) -> Option<bool> {
            self.0.get(identifier.name.as_str())?.flag
        }
    }

    let mut constants = FxHashMap::default();
    for statement in &program.body {
        let declaration = match statement {
            Statement::VariableDeclaration(declaration) => declaration,
            Statement::ExportDeclaration(export) => match &export.declaration {
                Declaration::VariableDeclaration(declaration) => declaration,
                _ => continue,
            },
            _ => continue,
        };
        if declaration.kind != VariableDeclarationKind::Const {
            continue;
        }
        for declarator in &declaration.declarations {
            let (BindingPattern::BindingIdentifier(binding), Some(init)) =
                (&declarator.id, &declarator.init)
            else {
                continue;
            };
            let name = binding.name.as_str();
            if reassigned.contains(name) || constants.contains_key(name) {
                continue;
            }
            let flag = match init {
                Expression::BooleanLiteral(literal) => Some(literal.value),
                _ => None,
            };
            let value = static_expression(init, &Constants(&constants));
            if value.is_some() || flag.is_some() {
                constants.insert(name.to_owned(), ModuleConstant { value, flag });
            }
        }
    }
    constants
}

/// A moment in the transform's walk.
type Tick = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct FrameId(u32);

/// A statement list (`function: false`) or the parameters of a function (`function: true`):
/// where the transform keeps what it learns.
struct Frame {
    parent: Option<FrameId>,
    function: bool,
    /// The body of a TypeScript namespace.
    namespace: bool,
    /// When the transform leaves it; `None` while open.
    exit: Option<Tick>,
}

/// A declaration of a symbol, as the transform learns it.
struct Learned {
    tick: Tick,
    frame: FrameId,
    hoisted: bool,
    facts: BindingFacts,
    /// Legacy may never learn it, or its value depends on one it may not learn.
    hazard: bool,
}

/// A binding the transform holds, replayed for one symbol.
struct Held {
    frame: FrameId,
    hoisted: bool,
    /// When it was last pushed (learned, or moved to an enclosing list), and the order among
    /// bindings pushed at the same moment: the last pushed wins a lookup.
    pushed: (Tick, u32),
    facts: BindingFacts,
    hazard: bool,
}

struct Collector<'s, 'a> {
    scoping: &'s Scoping,
    collect_at: CollectAt,
    reassigned: &'s FxHashSet<String>,
    constants: &'s FxHashMap<String, ModuleConstant>,
    frames: Vec<Frame>,
    /// The innermost open frame.
    frame: FrameId,
    tick: Tick,
    declarations: FxHashMap<SymbolId, Vec<Learned>>,
    /// Names of `var`s that escape a namespace body.
    escaping: FxHashSet<String>,
    /// The expression-container depth at each JSX element or fragment being walked: a JSX node
    /// entered at a deeper one sits in an expression, and is a root of its own.
    jsx: Vec<u32>,
    containers: u32,
    /// Roots whose setup the transform hoists before their statement (a `var` initializer or a
    /// `return` directly in a statement list), with that list.
    statement_roots: FxHashMap<NodeId, FrameId>,
    /// The roots being walked: the list each one's setup is hoisted into, if any.
    roots: Vec<Option<FrameId>>,
    /// Identifiers of nested roots, answered once every declaration is known.
    nested: Vec<NestedQuery<'a>>,
    /// The `<Show>` elements `lowerShow` rewrites: their children are a nested root.
    shows: Option<&'s crate::ShowFacts>,
    /// The next statement list is a namespace body.
    namespace_list: bool,
    visible: FxHashMap<NodeId, Visible>,
}

/// An identifier of a nested root: when the source order reaches it, and the statement lists
/// that may defer its root to their end.
struct NestedQuery<'a> {
    node: NodeId,
    name: Ident<'a>,
    reference: Option<oxc_syntax::reference::ReferenceId>,
    at: Tick,
    lists: Vec<FrameId>,
}

impl<'a> Collector<'_, 'a> {
    fn next_tick(&mut self) -> Tick {
        self.tick += 1;
        self.tick
    }

    fn open(&mut self, function: bool) {
        let id = FrameId(self.frames.len() as u32);
        self.frames.push(Frame {
            parent: (!self.frames.is_empty()).then_some(self.frame),
            function,
            namespace: std::mem::take(&mut self.namespace_list),
            exit: None,
        });
        self.frame = id;
    }

    fn close(&mut self) {
        let tick = self.next_tick();
        let frame = &mut self.frames[self.frame.0 as usize];
        frame.exit = Some(tick);
        self.frame = frame.parent.expect("the program frame is never closed");
    }

    fn learn(&mut self, binding: &BindingIdentifier<'_>, hoisted: bool, facts: BindingFacts) {
        self.learn_with_hazard(binding, hoisted, facts, false);
    }

    fn learn_with_hazard(
        &mut self,
        binding: &BindingIdentifier<'_>,
        hoisted: bool,
        facts: BindingFacts,
        hazard: bool,
    ) {
        let Some(symbol) = binding.symbol_id.get() else {
            return;
        };
        if hoisted {
            let mut frame = Some(self.frame);
            while let Some(id) = frame {
                let current = &self.frames[id.0 as usize];
                if current.function {
                    break;
                }
                if current.namespace {
                    self.escaping.insert(binding.name.to_string());
                    break;
                }
                frame = current.parent;
            }
        }
        let tick = self.next_tick();
        self.declarations.entry(symbol).or_default().push(Learned {
            tick,
            frame: self.frame,
            hoisted,
            facts,
            hazard,
        });
    }

    fn learn_pattern(&mut self, pattern: &BindingPattern<'_>, hoisted: bool, is_const: bool) {
        let mut bindings = Vec::new();
        binding_identifiers(pattern, &mut bindings);
        for binding in bindings {
            let facts = BindingFacts {
                is_const,
                ..BindingFacts::default()
            };
            self.learn(binding, hoisted, facts);
        }
    }

    fn learn_params(&mut self, params: &FormalParameters<'_>) {
        let mut bindings = Vec::new();
        for param in &params.items {
            binding_identifiers(&param.pattern, &mut bindings);
        }
        if let Some(rest) = &params.rest {
            binding_identifiers(&rest.rest.argument, &mut bindings);
        }
        for binding in bindings {
            self.learn(binding, false, BindingFacts::default());
        }
    }

    /// Legacy's `BindingTable::collect`.
    fn collect(&mut self, statement: &Statement<'_>) {
        match statement {
            Statement::ExportDeclaration(export) => match &export.declaration {
                Declaration::VariableDeclaration(declaration) => {
                    self.collect_variables(declaration);
                }
                Declaration::FunctionDeclaration(function) => self.collect_function(function),
                _ => {}
            },
            Statement::VariableDeclaration(declaration) => self.collect_variables(declaration),
            Statement::FunctionDeclaration(function) => self.collect_function(function),
            Statement::ImportDeclaration(import) => {
                for specifier in import.specifiers.iter().flatten() {
                    let namespace_import = matches!(
                        specifier,
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(_)
                    );
                    let facts = BindingFacts {
                        is_const: true,
                        namespace_import,
                        ..BindingFacts::default()
                    };
                    self.learn(specifier.local(), false, facts);
                }
            }
            _ => {}
        }
    }

    fn collect_function(&mut self, function: &Function<'_>) {
        if let Some(id) = &function.id {
            let facts = BindingFacts {
                is_function: true,
                ..BindingFacts::default()
            };
            self.learn(id, false, facts);
        }
    }

    fn collect_variables(&mut self, declaration: &VariableDeclaration<'_>) {
        let is_const = declaration.kind == VariableDeclarationKind::Const;
        let hoisted = declaration.kind == VariableDeclarationKind::Var;
        let declarators = &declaration.declarations;
        for (index, declarator) in declarators.iter().enumerate() {
            let BindingPattern::BindingIdentifier(binding) = &declarator.id else {
                self.learn_pattern(&declarator.id, hoisted, is_const);
                continue;
            };
            let mut facts = BindingFacts {
                is_const,
                ..BindingFacts::default()
            };
            let mut hazard = self.collect_at == CollectAt::StatementEnd
                && declarators[index + 1..]
                    .iter()
                    .any(|later| matches!(later.init, Some(Expression::JSXElement(_))));
            if let Some(init) = &declarator.init {
                facts.is_function = matches!(
                    init,
                    Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)
                );
                if !self.reassigned.contains(binding.name.as_str()) {
                    if let Expression::BooleanLiteral(literal) = init {
                        facts.flag = Some(literal.value);
                    }
                    // Evaluated before it is learned: earlier declarators are visible, the
                    // binding itself is not.
                    let resolve = AtTick {
                        collector: self,
                        at: self.tick + 1,
                        unknown: std::cell::Cell::new(false),
                    };
                    facts.value = static_expression(init, &resolve);
                    hazard |= resolve.unknown.get();
                }
            }
            self.learn_with_hazard(binding, hoisted, facts, hazard);
        }
    }

    /// The binding visible at `identifier` at moment `at`.
    fn visible_at(&self, identifier: &IdentifierReference<'_>, at: Tick) -> Visible {
        self.visible_name_at(identifier.name, identifier.reference_id.get(), at)
    }

    fn visible_name_at(
        &self,
        name: Ident<'_>,
        reference: Option<oxc_syntax::reference::ReferenceId>,
        at: Tick,
    ) -> Visible {
        if self.escaping.contains(name.as_str()) {
            return Visible::Unknown;
        }
        let Some(reference) = reference else {
            return Visible::Unknown;
        };
        let scope = self.scoping.get_reference(reference).scope_id();
        let mut best: Option<Held> = None;
        for scope in self.scoping.scope_ancestors(scope) {
            let Some(symbol) = self.scoping.get_binding(scope, name) else {
                continue;
            };
            if let Some(held) = self.replay(symbol, at)
                && best.as_ref().is_none_or(|best| held.pushed > best.pushed)
            {
                best = Some(held);
            }
        }
        match best {
            Some(held) if held.hazard => Visible::Unknown,
            Some(held) => Visible::Binding(held.facts),
            None => Visible::Unbound(self.constants.get(name.as_str()).cloned()),
        }
    }

    /// Whether a declaration of `name` visible from `reference` is learned after `at` in one of
    /// `lists`, or in a list whose `var`s move into one of them.
    fn learned_later(
        &self,
        name: Ident<'_>,
        reference: oxc_syntax::reference::ReferenceId,
        at: Tick,
        lists: &[FrameId],
    ) -> bool {
        let scope = self.scoping.get_reference(reference).scope_id();
        self.scoping.scope_ancestors(scope).any(|scope| {
            let Some(symbol) = self.scoping.get_binding(scope, name) else {
                return false;
            };
            self.declarations.get(&symbol).is_some_and(|learned| {
                learned.iter().filter(|d| d.tick > at).any(|declaration| {
                    let mut frame = Some(declaration.frame);
                    while let Some(id) = frame {
                        if lists.contains(&id) {
                            return true;
                        }
                        let current = &self.frames[id.0 as usize];
                        if !declaration.hoisted || current.function {
                            return false;
                        }
                        frame = current.parent;
                    }
                    false
                })
            })
        })
    }

    /// Answers the identifiers of nested roots (see [`StaticValues`]).
    fn resolve_nested(&mut self) {
        for query in std::mem::take(&mut self.nested) {
            let mut visible = self.visible_name_at(query.name, query.reference, query.at);
            if let Some(reference) = query.reference
                && !query.lists.is_empty()
                && self.learned_later(query.name, reference, query.at, &query.lists)
            {
                visible = Visible::Unknown;
            }
            self.visible.insert(query.node, visible);
        }
    }

    /// The JSX nodes of `statement` the transform lowers with their setup hoisted before it.
    fn note_statement_roots(&mut self, statement: &Statement<'_>) {
        let declaration = match statement {
            Statement::VariableDeclaration(declaration) => declaration,
            Statement::ExportDeclaration(export) => match &export.declaration {
                Declaration::VariableDeclaration(declaration) => declaration,
                _ => return,
            },
            Statement::ReturnStatement(statement) => {
                if let Some(node) = statement.argument.as_ref().and_then(jsx_node) {
                    self.statement_roots.insert(node, self.frame);
                }
                return;
            }
            _ => return,
        };
        let any_jsx = declaration.declarations.iter().any(|declarator| {
            declarator.init.as_ref().is_some_and(|init| {
                matches!(
                    init.get_inner_expression(),
                    Expression::JSXElement(_) | Expression::JSXFragment(_)
                )
            })
        });
        if any_jsx {
            for declarator in &declaration.declarations {
                if let Some(node) = declarator.init.as_ref().and_then(jsx_node) {
                    self.statement_roots.insert(node, self.frame);
                }
            }
        }
    }

    /// The binding of `symbol` the transform holds at `at`, if any: its declarations learned
    /// before `at`, merged and moved as the transform's binding table does.
    fn replay(&self, symbol: SymbolId, at: Tick) -> Option<Held> {
        let learned = self.declarations.get(&symbol)?;
        let mut held: Vec<Held> = Vec::new();
        let mut order = 0;
        for declaration in learned.iter().take_while(|d| d.tick < at) {
            self.leave_frames(&mut held, declaration.tick, &mut order);
            // A redeclaration in the same list merges into the last binding held there.
            let same = held
                .iter_mut()
                .filter(|h| h.frame == declaration.frame)
                .max_by_key(|h| h.pushed);
            if let Some(existing) = same {
                let facts = &declaration.facts;
                existing.hoisted |= declaration.hoisted;
                existing.facts.is_const |= facts.is_const;
                existing.facts.is_function |= facts.is_function;
                existing.facts.namespace_import |= facts.namespace_import;
                if facts.value.is_some() {
                    existing.facts.value.clone_from(&facts.value);
                }
                if facts.flag.is_some() {
                    existing.facts.flag = facts.flag;
                }
                existing.hazard |= declaration.hazard;
            } else {
                order += 1;
                held.push(Held {
                    frame: declaration.frame,
                    hoisted: declaration.hoisted,
                    pushed: (declaration.tick, order),
                    facts: declaration.facts.clone(),
                    hazard: declaration.hazard,
                });
            }
        }
        self.leave_frames(&mut held, at, &mut order);
        held.into_iter().max_by_key(|h| h.pushed)
    }

    /// Applies every frame exit before `until`: a statement list hands its `var`s to the
    /// enclosing frame (pushed again, in the order they were held) and drops the rest; a
    /// function drops everything.
    fn leave_frames(&self, held: &mut Vec<Held>, until: Tick, order: &mut u32) {
        loop {
            let next = held
                .iter()
                .filter_map(|h| {
                    let exit = self.frames[h.frame.0 as usize].exit?;
                    (exit < until).then_some((exit, h.frame.0))
                })
                .min();
            let Some((exit, index)) = next else {
                return;
            };
            let id = FrameId(index);
            let frame = &self.frames[index as usize];
            let mut leaving: Vec<Held> = Vec::new();
            let mut index = 0;
            while index < held.len() {
                if held[index].frame == id {
                    leaving.push(held.swap_remove(index));
                } else {
                    index += 1;
                }
            }
            leaving.sort_by_key(|h| h.pushed);
            if frame.function {
                continue;
            }
            let parent = frame
                .parent
                .expect("a statement list has an enclosing frame");
            for mut binding in leaving.into_iter().filter(|h| h.hoisted) {
                *order += 1;
                binding.frame = parent;
                binding.pushed = (exit, *order);
                held.push(binding);
            }
        }
    }

    /// Records what every evaluable identifier of a JSX root sees: a top-level root's now, a
    /// nested root's once every declaration is known.
    fn query_root(&mut self, root: JsxRoot<'_, 'a>, node: NodeId) {
        let nested = self
            .jsx
            .last()
            .is_some_and(|&depth| self.containers > depth);
        if !nested && !self.jsx.is_empty() {
            return;
        }
        let at = self.next_tick();
        let mut identifiers = Vec::new();
        let shows = self.shows;
        match root {
            JsxRoot::Element(element) => element_identifiers(element, shows, &mut identifiers),
            JsxRoot::Fragment(fragment) => {
                children_identifiers(&fragment.children, shows, &mut identifiers)
            }
        }
        if nested {
            self.query_nested(identifiers, at);
        } else {
            for identifier in identifiers {
                let visible = self.visible_at(identifier, at);
                self.visible.insert(identifier.node_id(), visible);
            }
        }
        self.roots.push(self.statement_roots.get(&node).copied());
    }

    /// Records the identifiers of a nested root, answered once every declaration is known.
    fn query_nested(&mut self, identifiers: Vec<&IdentifierReference<'a>>, at: Tick) {
        let lists: Vec<FrameId> = self.roots.iter().flatten().copied().collect();
        for identifier in identifiers {
            self.nested.push(NestedQuery {
                node: identifier.node_id(),
                name: identifier.name,
                reference: identifier.reference_id.get(),
                at,
                lists: lists.clone(),
            });
        }
    }

    /// A lowered `<Show>`'s children: the fragment its ternary renders, a nested root.
    fn query_show_body(&mut self, element: &JSXElement<'a>) {
        if self
            .shows
            .is_some_and(|shows| shows.get(element.node_id()).is_some())
        {
            let at = self.next_tick();
            let mut identifiers = Vec::new();
            children_identifiers(&element.children, self.shows, &mut identifiers);
            self.query_nested(identifiers, at);
        }
    }

    /// Leaves a JSX node entered with [`Self::query_root`].
    fn leave_jsx(&mut self, root: bool) {
        self.jsx.pop();
        if root {
            self.roots.pop();
        }
    }

    fn is_root(&self) -> bool {
        self.jsx.last().is_none_or(|&depth| self.containers > depth)
    }
}

/// Resolves identifiers of an initializer at the moment it is evaluated.
struct AtTick<'c, 's, 'a> {
    collector: &'c Collector<'s, 'a>,
    at: Tick,
    unknown: std::cell::Cell<bool>,
}

impl AtTick<'_, '_, '_> {
    fn visible(&self, identifier: &IdentifierReference<'_>) -> Visible {
        let visible = self.collector.visible_at(identifier, self.at);
        if visible == Visible::Unknown {
            self.unknown.set(true);
        }
        visible
    }
}

impl Resolve for AtTick<'_, '_, '_> {
    fn value(&self, identifier: &IdentifierReference<'_>) -> Option<StaticValue> {
        self.visible(identifier).value().cloned()
    }

    fn flag(&self, identifier: &IdentifierReference<'_>) -> Option<bool> {
        self.visible(identifier).flag()
    }
}

#[derive(Clone, Copy)]
enum JsxRoot<'n, 'a> {
    Element(&'n JSXElement<'a>),
    Fragment(&'n JSXFragment<'a>),
}

fn element_identifiers<'n, 'a>(
    element: &'n JSXElement<'a>,
    shows: Option<&crate::ShowFacts>,
    out: &mut Vec<&'n IdentifierReference<'a>>,
) {
    // A lowered `<Show>` becomes a ternary whose test (`when`) is read as a static flag; its
    // children are a root of their own.
    if shows.is_some_and(|shows| shows.get(element.node_id()).is_some()) {
        for attribute in &element.opening_element.attributes {
            if let JSXAttributeItem::Attribute(attribute) = attribute
                && matches!(&attribute.name, JSXAttributeName::Identifier(name) if name.name == "when")
                && let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
                && let Some(expression) = container.expression.as_expression()
            {
                evaluable_identifiers(expression, out);
            }
        }
        return;
    }
    for attribute in &element.opening_element.attributes {
        match attribute {
            JSXAttributeItem::Attribute(attribute) => {
                if let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
                    && let Some(expression) = container.expression.as_expression()
                {
                    evaluable_identifiers(expression, out);
                }
            }
            JSXAttributeItem::SpreadAttribute(spread) => {
                evaluable_identifiers(&spread.argument, out);
            }
        }
    }
    children_identifiers(&element.children, shows, out);
}

fn children_identifiers<'n, 'a>(
    children: &'n [JSXChild<'a>],
    shows: Option<&crate::ShowFacts>,
    out: &mut Vec<&'n IdentifierReference<'a>>,
) {
    for child in children {
        match child {
            JSXChild::Element(element) => element_identifiers(element, shows, out),
            JSXChild::Fragment(fragment) => children_identifiers(&fragment.children, shows, out),
            JSXChild::ExpressionContainer(container) => {
                if let Some(expression) = container.expression.as_expression() {
                    evaluable_identifiers(expression, out);
                }
            }
            JSXChild::Spread(spread) => evaluable_identifiers(&spread.expression, out),
            JSXChild::Text(_) => {}
        }
    }
}

/// The identifiers static evaluation can reach from `expression`: through operators, template
/// literals, conditionals and object and array literals (and `!`/`as`, which a ref looks
/// through), never into calls, members, functions or JSX.
fn evaluable_identifiers<'n, 'a>(
    expression: &'n Expression<'a>,
    out: &mut Vec<&'n IdentifierReference<'a>>,
) {
    match expression {
        Expression::Identifier(identifier) => out.push(identifier),
        Expression::UnaryExpression(unary) => evaluable_identifiers(&unary.argument, out),
        Expression::BinaryExpression(binary) => {
            evaluable_identifiers(&binary.left, out);
            evaluable_identifiers(&binary.right, out);
        }
        Expression::LogicalExpression(logical) => {
            evaluable_identifiers(&logical.left, out);
            evaluable_identifiers(&logical.right, out);
        }
        Expression::ConditionalExpression(conditional) => {
            evaluable_identifiers(&conditional.test, out);
            evaluable_identifiers(&conditional.consequent, out);
            evaluable_identifiers(&conditional.alternate, out);
        }
        Expression::ParenthesizedExpression(parenthesized) => {
            evaluable_identifiers(&parenthesized.expression, out);
        }
        // A `ref` looks through `!` and `as` to its target (a component's through `satisfies`
        // too).
        Expression::TSNonNullExpression(inner) => evaluable_identifiers(&inner.expression, out),
        Expression::TSAsExpression(inner) => evaluable_identifiers(&inner.expression, out),
        Expression::TSSatisfiesExpression(inner) => evaluable_identifiers(&inner.expression, out),
        Expression::TemplateLiteral(template) => {
            for expression in &template.expressions {
                evaluable_identifiers(expression, out);
            }
        }
        Expression::ObjectExpression(object) => {
            for property in &object.properties {
                if let ObjectPropertyKind::ObjectProperty(property) = property {
                    if property.key.is_computed()
                        && let Some(key) = property.key.as_expression()
                    {
                        evaluable_identifiers(key, out);
                    }
                    evaluable_identifiers(&property.value, out);
                }
            }
        }
        Expression::ArrayExpression(array) => {
            for element in &array.elements {
                if let Some(expression) = element.as_expression() {
                    evaluable_identifiers(expression, out);
                }
            }
        }
        _ => {}
    }
}

/// The bindings a pattern declares, each name once, in source order.
fn binding_identifiers<'n, 'a>(
    pattern: &'n BindingPattern<'a>,
    out: &mut Vec<&'n BindingIdentifier<'a>>,
) {
    match pattern {
        BindingPattern::BindingIdentifier(binding) => {
            if !out.iter().any(|b| b.name == binding.name) {
                out.push(binding);
            }
        }
        BindingPattern::ArrayPattern(array) => {
            for element in array.elements.iter().flatten() {
                binding_identifiers(element, out);
            }
            if let Some(rest) = &array.rest {
                binding_identifiers(&rest.argument, out);
            }
        }
        BindingPattern::ObjectPattern(object) => {
            for property in &object.properties {
                binding_identifiers(&property.value, out);
            }
            if let Some(rest) = &object.rest {
                binding_identifiers(&rest.argument, out);
            }
        }
        BindingPattern::AssignmentPattern(assignment) => {
            binding_identifiers(&assignment.left, out);
        }
    }
}

/// The JSX node a statement-position expression is, if any.
fn jsx_node(expression: &Expression<'_>) -> Option<NodeId> {
    match expression {
        Expression::JSXElement(element) => Some(element.node_id()),
        Expression::JSXFragment(fragment) => Some(fragment.node_id()),
        _ => None,
    }
}

impl<'a> Visit<'a> for Collector<'_, 'a> {
    fn visit_program(&mut self, program: &Program<'a>) {
        self.open(true);
        walk::walk_program(self, program);
    }

    // Every statement list: program and function bodies, blocks, switch cases, static blocks
    // and namespace bodies.
    fn visit_statements(&mut self, statements: &oxc_allocator::Vec<'a, Statement<'a>>) {
        self.open(false);
        for statement in statements {
            self.note_statement_roots(statement);
            if self.collect_at == CollectAt::StatementStart {
                self.collect(statement);
            }
            self.visit_statement(statement);
            if self.collect_at == CollectAt::StatementEnd {
                self.collect(statement);
            }
        }
        self.close();
    }

    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        self.open(true);
        self.learn_params(&function.params);
        walk::walk_function(self, function, flags);
        self.close();
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        self.open(true);
        self.learn_params(&arrow.params);
        walk::walk_arrow_function_expression(self, arrow);
        self.close();
    }

    fn visit_static_block(&mut self, block: &StaticBlock<'a>) {
        self.open(true);
        walk::walk_static_block(self, block);
        self.close();
    }

    fn visit_ts_module_block(&mut self, block: &TSModuleBlock<'a>) {
        self.namespace_list = true;
        walk::walk_ts_module_block(self, block);
        self.namespace_list = false;
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        let root = self.is_root();
        if root {
            self.query_root(JsxRoot::Element(element), element.node_id());
        }
        self.query_show_body(element);
        self.jsx.push(self.containers);
        walk::walk_jsx_element(self, element);
        self.leave_jsx(root);
    }

    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        let root = self.is_root();
        if root {
            self.query_root(JsxRoot::Fragment(fragment), fragment.node_id());
        }
        self.jsx.push(self.containers);
        walk::walk_jsx_fragment(self, fragment);
        self.leave_jsx(root);
    }

    fn visit_jsx_expression_container(&mut self, container: &JSXExpressionContainer<'a>) {
        self.containers += 1;
        walk::walk_jsx_expression_container(self, container);
        self.containers -= 1;
    }

    fn visit_jsx_spread_child(&mut self, spread: &JSXSpreadChild<'a>) {
        self.containers += 1;
        walk::walk_jsx_spread_child(self, spread);
        self.containers -= 1;
    }

    fn visit_jsx_spread_attribute(&mut self, spread: &JSXSpreadAttribute<'a>) {
        self.containers += 1;
        walk::walk_jsx_spread_attribute(self, spread);
        self.containers -= 1;
    }
}
