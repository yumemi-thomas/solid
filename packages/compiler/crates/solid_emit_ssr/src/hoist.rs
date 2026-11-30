//! `hoistProps` (on by default): each component props object with a getter, inside a function,
//! becomes a module-level constructor whose getters are shared across instances and read what
//! they close over off the instance (legacy `ssr/props.rs`, Babel's `ssr/props.ts`):
//!
//! ```js
//! var _m$ = Symbol();
//! var _d$ = { get() { const label = this[_m$]; return label(); }, enumerable: true, configurable: true };
//! function _P$(_p, _p2) { this[_m$] = _p; this.as = _p2; Object.defineProperty(this, "label", _d$); }
//! _P$.prototype = Object.prototype;
//! Comp(new _P$(label, "a"))
//! ```
//!
//! A site keeps its literal when a body closes over a binding that may change (assigned anywhere,
//! a generated write such as an assignable ref's `el = r$` included, or declared twice), is
//! declared after the site, is a temp written outside it, or uses its receiver (`this`,
//! `arguments`, `super`, `new.target` outside a function of its own) or a private name.
//!
//! The pass is the last step of the SSR `jsx` pass, one post-order walk over the spliced program,
//! because what a getter closes over, and in which order, is what its output reads: a nested
//! template's temps are assigned before the values written in place, a folded value reads
//! nothing, a dropped handler's writes are gone. Nothing is analyzed twice. A source identifier
//! keeps its reference into the untouched tree's [`Scoping`] (the builder copies it onto the
//! identifiers it writes for a source binding: a component's tag, a ref's target), and the
//! output's own names are described by the [`Registry`] the builder and the splicer fill: the
//! temps declared bare and where, the refs evaluated before a call, the `this` captures, the
//! capture arrows legacy treats as module-level code, the writes the output adds and the source
//! code it drops. Whether a binding is declared before the site is read from the declarations
//! the walk has entered, a function's declaration hoisted from its flags.
//!
//! The names (`_m$`, `_P$`, `_d$`, Babel's `_p` sequence) have counters of their own, checked
//! against the source's names only, and are allocated in the walk's order, as legacy's are.

use oxc_allocator::{TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::{Visit, VisitMut, walk, walk_mut};
use oxc_semantic::{ReferenceId, Scoping, SymbolFlags, SymbolId};
use oxc_span::{SPAN, Span};
use oxc_str::{Ident, Str};
use oxc_syntax::node::NodeId;
use oxc_syntax::operator::{AssignmentOperator, BinaryOperator, UnaryOperator};
use oxc_syntax::scope::ScopeFlags;
use rustc_hash::{FxHashMap, FxHashSet};

const RECEIVER_MESSAGE: &str = "A props getter was read on an object that is not its props (a copied property descriptor?). Read through the props object, or use omit()/merge().";

/// What the output adds that the untouched tree cannot tell: filled while building and splicing,
/// read by [`hoist_props`].
#[derive(Default)]
pub struct Registry<'a> {
    /// The components built, by each props object they wrote (its arena address, which splicing
    /// keeps): generated TSRX components share a span start, and each keeps its own root.
    sites: FxHashMap<usize, Site<'a>>,
    /// The components built, by their element's span start: legacy takes any object spanned
    /// there for a candidate (every object it writes is spanned like the element), so this is
    /// the candidate set, and the site of a candidate the output did not write as props.
    starts: FxHashMap<u32, Site<'a>>,
    /// The starts that two components built differently share: an unregistered candidate there
    /// has no single site.
    shared: FxHashSet<u32>,
    /// Whether a component wrote a getter: only then is there a props object to rewrite.
    getters: bool,
    /// The temps declared bare, by name (generated names are unique in the module).
    temps: FxHashMap<&'a str, BareTemp>,
    /// Each `_self$`, and the source node its `const _self$ = this;` goes in (`None` for a
    /// capture arrow around its root, which no getter holds).
    captures: FxHashMap<&'a str, Option<NodeId>>,
    /// The span starts of the capture arrows around module-level roots: module-level code to
    /// Babel, so no function a site sits in.
    transparent: FxHashSet<u32>,
    /// The references whose targets the output also writes (an assignable ref's `el = r$`).
    generated_writes: Vec<ReferenceId>,
    /// The source expressions the output drops (handlers and `prop:` values), for the writes
    /// they take with them.
    dropped: Vec<Expression<'a>>,
}

/// A component built: the root it was built with, and the refs called before it.
#[derive(Clone, PartialEq)]
struct Site<'a> {
    root: usize,
    /// The `_ref$` of each ref called in the component's setup, which its ref method reads.
    call_refs: Vec<&'a str>,
}

/// What a candidate's site is.
enum Lookup<'r, 'a> {
    Site(&'r Site<'a>),
    /// Not spanned where a component starts.
    NotACandidate,
    /// Not a props object the output wrote, at a start two different components share.
    Ambiguous,
}

/// An object literal's identity: where the arena holds it.
fn address(literal: &ObjectExpression<'_>) -> usize {
    std::ptr::from_ref(literal).addr()
}

/// A temp declared bare: the root it belongs to, and where its declaration ends up.
#[derive(Clone, Copy)]
struct BareTemp {
    root: usize,
    home: Home,
}

/// Where a bare temp is declared.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Home {
    /// A `var` whose scope is the program's.
    Program,
    /// A `var` in a function (or a class static block, or a namespace).
    Function,
    /// A parameter of an arrow called in place.
    Parameter,
}

impl<'a> Registry<'a> {
    /// A component built with the root lowered `root`-th, `call_refs` its setup's refs, its props
    /// with a getter or not, and `objects` what its props are made of (the object literals
    /// spanned like the element are its props objects).
    pub(crate) fn site(
        &mut self,
        span: Span,
        root: usize,
        call_refs: Vec<&'a str>,
        getter: bool,
        objects: &[Expression<'a>],
    ) {
        self.getters |= getter;
        let site = Site { root, call_refs };
        for object in objects {
            if let Expression::ObjectExpression(literal) = object
                && literal.span.start == span.start
            {
                self.sites.insert(address(literal), site.clone());
            }
        }
        if let Some(other) = self.starts.get(&span.start)
            && *other != site
        {
            self.shared.insert(span.start);
        }
        self.starts.insert(span.start, site);
    }

    /// The site of a candidate: its own, or its start's when that start has one.
    fn site_of(&self, literal: &ObjectExpression<'a>) -> Lookup<'_, 'a> {
        if let Some(site) = self.sites.get(&address(literal)) {
            return Lookup::Site(site);
        }
        match self.starts.get(&literal.span.start) {
            None => Lookup::NotACandidate,
            Some(_) if self.shared.contains(&literal.span.start) => Lookup::Ambiguous,
            Some(site) => Lookup::Site(site),
        }
    }

    /// A temp of the root lowered `root`-th, declared bare at `home`.
    pub fn bare_temp(&mut self, name: &'a str, root: usize, home: Home) {
        self.temps.insert(name, BareTemp { root, home });
    }

    /// The temps declared as an arrow's parameters instead.
    pub fn parameters(&mut self, names: &[&'a str]) {
        for name in names {
            if let Some(temp) = self.temps.get_mut(name) {
                temp.home = Home::Parameter;
            }
        }
    }

    /// A `this` capture, placed in `node` (a function's top, or before a statement).
    pub fn capture(&mut self, name: &'a str, node: Option<NodeId>) {
        self.captures.insert(name, node);
    }

    /// A capture arrow around a module-level root, spanned `span`.
    pub fn transparent(&mut self, span: Span) {
        self.transparent.insert(span.start);
    }

    pub(crate) fn generated_write(&mut self, reference: Option<ReferenceId>) {
        self.generated_writes.extend(reference);
    }

    pub(crate) fn dropped(&mut self, expressions: impl IntoIterator<Item = Expression<'a>>) {
        self.dropped.extend(expressions);
    }

    /// Whether a component wrote a getter: only then is there a props object to rewrite.
    pub fn has_getters(&self) -> bool {
        self.getters
    }
}

/// What the pass reads beside the program and the registry.
pub struct Context<'c> {
    pub scoping: &'c Scoping,
    /// Whether the source spells a name: generated names avoid these.
    pub taken: &'c dyn Fn(&str) -> bool,
    /// The positions the source's comments are attached to.
    pub commented: FxHashSet<u32>,
    pub dev: bool,
}

/// Rewrites every props object to hoist, in legacy's order, and returns the module-level shapes
/// for the prelude: `var _m$ = Symbol(), …;`, then each site's descriptors, constructor and
/// prototype. `None` when legacy would plan an object whose site is unknown here (not a props
/// object the output wrote, at a span start two different components share).
pub fn hoist_props<'a>(
    ast: &AstBuilder<'a>,
    program: &mut Program<'a>,
    registry: &Registry<'a>,
    cx: &Context<'_>,
) -> Option<Vec<Statement<'a>>> {
    let scoping = cx.scoping;
    let generated_writes = registry
        .generated_writes
        .iter()
        .filter_map(|&reference| scoping.get_reference(reference).symbol_id())
        .collect();
    let captures: FxHashMap<NodeId, &'a str> = registry
        .captures
        .iter()
        .filter_map(|(&name, &node)| Some((node?, name)))
        .collect();
    let mut hoister = Hoister {
        ast,
        registry,
        cx,
        captures: &captures,
        generated_writes,
        dropped_writes: None,
        depth: 0,
        declarations: FxHashMap::default(),
        symbol_index: 0,
        ctor_index: 0,
        descriptor_index: 0,
        param_index: 0,
        symbols: Vec::new(),
        hoisted: Vec::new(),
        removed: FxHashSet::default(),
        ambiguous: false,
    };
    hoister.visit_program(program);
    if hoister.ambiguous {
        return None;
    }
    if !hoister.removed.is_empty() {
        TempCleanup {
            removed: &hoister.removed,
        }
        .visit_program(program);
    }
    let mut out = Vec::with_capacity(hoister.hoisted.len() + 1);
    if !hoister.symbols.is_empty() {
        let declarators = ArenaVec::from_iter_in(
            hoister.symbols.iter().map(|name| {
                let symbol = Expression::new_call_expression(
                    SPAN,
                    identifier(ast, "Symbol"),
                    None,
                    ArenaVec::new_in(ast),
                    false,
                    ast,
                );
                declarator(ast, name, Some(symbol))
            }),
            ast,
        );
        out.push(var_statement(ast, declarators));
    }
    out.extend(hoister.hoisted);
    Some(out)
}

/// Where a binding the walk entered is declared: legacy reads the declaring node's span, except
/// for parameters and functions, which are initialized whenever a body can read them.
#[derive(Clone, Copy)]
enum Declared {
    Always,
    At(Span),
}

struct Hoister<'r, 'a> {
    ast: &'r AstBuilder<'a>,
    registry: &'r Registry<'a>,
    cx: &'r Context<'r>,
    /// Each capture's placement node, and its name.
    captures: &'r FxHashMap<NodeId, &'a str>,
    /// The symbols the output writes beside the source's writes.
    generated_writes: FxHashSet<SymbolId>,
    /// The writes the dropped source expressions take with them, per symbol (counted when first
    /// asked).
    dropped_writes: Option<FxHashMap<SymbolId, u32>>,
    /// The functions around the walk (a module-level capture arrow aside).
    depth: usize,
    /// The first value declaration of each binding the walk entered (module-level ones aside).
    declarations: FxHashMap<SymbolId, Declared>,
    symbol_index: usize,
    ctor_index: usize,
    descriptor_index: usize,
    param_index: usize,
    /// `_m$`, `_m$2`, …: one per capture position, shared by every site.
    symbols: Vec<String>,
    hoisted: Vec<Statement<'a>>,
    /// The bare temps that moved into a getter: their declarations go.
    removed: FxHashSet<&'a str>,
    /// Whether a candidate with a getter had no single site.
    ambiguous: bool,
}

/// What a props object's member is.
enum Member {
    Data,
    Getter,
    Ref,
}

/// A site's plan: what its bodies close over, in first-use order, and each method's own.
struct SitePlan<'a> {
    captures: Vec<Capture<'a>>,
    /// One per getter or `ref` method, in property order.
    methods: Vec<MethodPlan<'a>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Binding<'a> {
    Source(SymbolId),
    Generated(&'a str),
}

struct Capture<'a> {
    binding: Binding<'a>,
    name: &'a str,
    /// The first reference's span, which the `new` argument carries.
    span: Span,
}

#[derive(Default)]
struct MethodPlan<'a> {
    /// Indices into the captures, in this body's first-use order.
    uses: Vec<usize>,
    /// The bare temps that live only in this body: declared here.
    temps: Vec<&'a str>,
}

impl<'a> VisitMut<'a> for Hoister<'_, 'a> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        // Inner sites first: an outer body then reads them as the `new` they become.
        walk_mut::walk_expression(self, expression);
        let Expression::ObjectExpression(literal) = expression else {
            return;
        };
        // A module-level site is built once: nothing to win.
        if self.depth == 0 {
            return;
        }
        let site = match self.registry.site_of(literal) {
            Lookup::Site(site) => site,
            Lookup::NotACandidate => return,
            Lookup::Ambiguous => {
                // Legacy plans it; which root's temps it moves is unknown here.
                self.ambiguous |= literal.properties.iter().any(|property| {
                    matches!(property, ObjectPropertyKind::ObjectProperty(p) if p.kind == PropertyKind::Get)
                });
                return;
            }
        };
        let plan = self.plan_site(literal, site);
        #[cfg(feature = "trace")]
        trace::record(literal.span, plan.as_ref());
        if let Some(plan) = plan {
            *expression = self.emit_site(literal, &plan);
        }
    }

    fn visit_function(&mut self, function: &mut Function<'a>, flags: ScopeFlags) {
        if let Some(id) = &function.id {
            self.declare(id, Declared::Always);
        }
        self.depth += 1;
        walk_mut::walk_function(self, function, flags);
        self.depth -= 1;
    }

    fn visit_arrow_function_expression(&mut self, arrow: &mut ArrowFunctionExpression<'a>) {
        // The capture arrow around a module-level root runs once, in place.
        if self.registry.transparent.contains(&arrow.span.start) {
            walk_mut::walk_arrow_function_expression(self, arrow);
            return;
        }
        self.depth += 1;
        walk_mut::walk_arrow_function_expression(self, arrow);
        self.depth -= 1;
    }

    fn visit_variable_declarator(&mut self, declarator: &mut VariableDeclarator<'a>) {
        let span = declarator.span;
        bound_names(&declarator.id, &mut |id| {
            self.declare(id, Declared::At(span))
        });
        walk_mut::walk_variable_declarator(self, declarator);
    }

    fn visit_class(&mut self, class: &mut Class<'a>) {
        if let Some(id) = &class.id {
            self.declare(id, Declared::At(class.span));
        }
        walk_mut::walk_class(self, class);
    }

    fn visit_formal_parameter(&mut self, parameter: &mut FormalParameter<'a>) {
        bound_names(&parameter.pattern, &mut |id| {
            self.declare(id, Declared::Always)
        });
        walk_mut::walk_formal_parameter(self, parameter);
    }

    fn visit_formal_parameter_rest(&mut self, parameter: &mut FormalParameterRest<'a>) {
        bound_names(&parameter.rest.argument, &mut |id| {
            self.declare(id, Declared::Always)
        });
        walk_mut::walk_formal_parameter_rest(self, parameter);
    }

    fn visit_catch_parameter(&mut self, parameter: &mut CatchParameter<'a>) {
        let span = parameter.span;
        bound_names(&parameter.pattern, &mut |id| {
            self.declare(id, Declared::At(span))
        });
        walk_mut::walk_catch_parameter(self, parameter);
    }

    fn visit_ts_enum_declaration(&mut self, declaration: &mut TSEnumDeclaration<'a>) {
        self.declare(&declaration.id, Declared::At(declaration.span));
        walk_mut::walk_ts_enum_declaration(self, declaration);
    }

    fn visit_ts_namespace_declaration(&mut self, declaration: &mut TSNamespaceDeclaration<'a>) {
        self.declare(&declaration.id, Declared::At(declaration.span));
        walk_mut::walk_ts_namespace_declaration(self, declaration);
    }

    fn visit_ts_import_equals_declaration(
        &mut self,
        declaration: &mut TSImportEqualsDeclaration<'a>,
    ) {
        self.declare(&declaration.id, Declared::At(declaration.span));
        walk_mut::walk_ts_import_equals_declaration(self, declaration);
    }
}

/// Drops the bare declarations of the temps that moved into a getter (a generated name is unique
/// in the module), and any declaration left empty, from the program as it is once every site is
/// rewritten: one in a body hoisted since stays, as legacy's cleanup never sees it.
struct TempCleanup<'r, 'a> {
    removed: &'r FxHashSet<&'a str>,
}

impl<'a> VisitMut<'a> for TempCleanup<'_, 'a> {
    fn visit_statements(&mut self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        walk_mut::walk_statements(self, statements);
        let removed = self.removed;
        statements.retain_mut(|statement| {
            let Statement::VariableDeclaration(declaration) = statement else {
                return true;
            };
            declaration.declarations.retain(|declarator| {
                !(declarator.init.is_none()
                    && matches!(&declarator.id, BindingPattern::BindingIdentifier(id)
                        if removed.contains(id.name.as_str())))
            });
            !declaration.declarations.is_empty()
        });
    }
}

/// Every identifier a pattern binds.
fn bound_names<'a>(pattern: &BindingPattern<'a>, f: &mut impl FnMut(&BindingIdentifier<'a>)) {
    match pattern {
        BindingPattern::BindingIdentifier(id) => f(id),
        BindingPattern::ObjectPattern(object) => {
            for property in &object.properties {
                bound_names(&property.value, f);
            }
            if let Some(rest) = &object.rest {
                bound_names(&rest.argument, f);
            }
        }
        BindingPattern::ArrayPattern(array) => {
            for element in array.elements.iter().flatten() {
                bound_names(element, f);
            }
            if let Some(rest) = &array.rest {
                bound_names(&rest.argument, f);
            }
        }
        BindingPattern::AssignmentPattern(assignment) => bound_names(&assignment.left, f),
    }
}

/// The key a constructor can define: a plain, non-computed name.
// Matches on oxc's nodes fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
fn key_name<'a>(property: &ObjectProperty<'a>) -> Option<&'a str> {
    if property.key.is_computed() {
        return None;
    }
    match &property.key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
        PropertyKey::StringLiteral(literal) | PropertyKey::StaticStringLiteral(literal) => {
            literal.value.as_str()
        }
        _ => None,
    }
}

impl<'a> Hoister<'_, 'a> {
    /// Notes the first value declaration of a binding the walk enters (module-level bindings are
    /// read live, so they are never asked about).
    fn declare(&mut self, id: &BindingIdentifier<'a>, declared: Declared) {
        let Some(symbol) = id.symbol_id.get() else {
            return;
        };
        let scoping = self.cx.scoping;
        if scoping.symbol_scope_id(symbol) == scoping.root_scope_id() {
            return;
        }
        self.declarations.entry(symbol).or_insert(declared);
    }

    fn plan_site(
        &mut self,
        literal: &ObjectExpression<'a>,
        site: &Site<'a>,
    ) -> Option<SitePlan<'a>> {
        // The shape: what a constructor can express.
        let mut seen: Vec<&str> = Vec::with_capacity(literal.properties.len());
        let mut members = Vec::with_capacity(literal.properties.len());
        let mut has_getter = false;
        for property in &literal.properties {
            let ObjectPropertyKind::ObjectProperty(property) = property else {
                return None;
            };
            let key = key_name(property)?;
            if key == "__proto__" || seen.contains(&key) {
                return None;
            }
            seen.push(key);
            members.push(match property.kind {
                PropertyKind::Set => return None,
                PropertyKind::Get => {
                    let Expression::FunctionExpression(_) = &property.value else {
                        return None;
                    };
                    has_getter = true;
                    Member::Getter
                }
                PropertyKind::Init if property.method => {
                    if key != "ref" || !matches!(property.value, Expression::FunctionExpression(_))
                    {
                        return None;
                    }
                    Member::Ref
                }
                PropertyKind::Init => Member::Data,
            });
        }
        if !has_getter {
            return None;
        }

        // What the bodies close over.
        let mut captures: Vec<Capture<'a>> = Vec::new();
        let mut methods = Vec::new();
        for (property, member) in literal.properties.iter().zip(&members) {
            let (Member::Getter | Member::Ref) = member else {
                continue;
            };
            let ObjectPropertyKind::ObjectProperty(property) = property else {
                unreachable!("checked above");
            };
            let Expression::FunctionExpression(function) = &property.value else {
                unreachable!("checked above");
            };
            let body = function.body.as_ref()?;
            let mut scan = Scan {
                scoping: self.cx.scoping,
                captures: self.captures,
                events: Vec::new(),
                declared: FxHashSet::default(),
                placed: FxHashSet::default(),
                functions: 0,
                fallback: false,
            };
            scan.visit_function_body(body);
            if scan.fallback {
                return None;
            }
            methods.push(self.resolve(&scan, literal.span, site, &mut captures)?);
        }
        Some(SitePlan { captures, methods })
    }

    /// Legacy's `BodyScan::reference` over one body's references, in order.
    fn resolve(
        &mut self,
        scan: &Scan<'_, 'a>,
        site_span: Span,
        site: &Site<'a>,
        captures: &mut Vec<Capture<'a>>,
    ) -> Option<MethodPlan<'a>> {
        let scoping = self.cx.scoping;
        let mut plan = MethodPlan::default();
        for event in &scan.events {
            let binding = match event.binding {
                Binding::Source(symbol) => {
                    // Module-level: read live from module level, as from here.
                    if scoping.symbol_scope_id(symbol) == scoping.root_scope_id() {
                        continue;
                    }
                    // Declared inside the body: moves with it.
                    if scan.declared.contains(&symbol) {
                        continue;
                    }
                    if event.write
                        || self.is_mutated(symbol)
                        || !self.declared_before(symbol, site_span)
                    {
                        return None;
                    }
                    event.binding
                }
                Binding::Generated(name) => {
                    if let Some(temp) = self.registry.temps.get(name) {
                        // At module level, or declared inside the body (the temps of another
                        // root lowered there).
                        if temp.home == Home::Program || temp.root != site.root {
                            continue;
                        }
                        if plan.temps.contains(&name) {
                            continue;
                        }
                        // Declared outside the body, every use inside it: it moves in.
                        if temp.home == Home::Function {
                            plan.temps.push(name);
                            continue;
                        }
                        // A parameter that the template assigns.
                        return None;
                    }
                    let captured = site.call_refs.contains(&name)
                        || self
                            .registry
                            .captures
                            .get(name)
                            .is_some_and(|_| !scan.placed.contains(name));
                    if !captured {
                        // Declared inside the body, or not declared by the time legacy reads
                        // the output (a template, a helper).
                        continue;
                    }
                    event.binding
                }
            };
            let index = match captures.iter().position(|c| c.binding == binding) {
                Some(index) => index,
                None => {
                    captures.push(Capture {
                        binding,
                        name: event.name,
                        span: event.span,
                    });
                    captures.len() - 1
                }
            };
            if !plan.uses.contains(&index) {
                plan.uses.push(index);
            }
        }
        Some(plan)
    }

    /// Babel's `!binding.constant`: written anywhere in the output, or declared twice.
    fn is_mutated(&mut self, symbol: SymbolId) -> bool {
        let scoping = self.cx.scoping;
        let written = !scoping
            .symbol_flags(symbol)
            .contains(SymbolFlags::ConstVariable)
            && (self.generated_writes.contains(&symbol) || {
                let writes = scoping
                    .get_resolved_references(symbol)
                    .filter(|reference| reference.is_write())
                    .count() as u32;
                writes > 0 && writes > self.dropped_writes(symbol)
            });
        written
            || scoping
                .symbol_redeclarations(symbol)
                .iter()
                .filter(|redeclaration| redeclaration.flags.intersects(SymbolFlags::Value))
                .nth(1)
                .is_some()
    }

    /// The writes to `symbol` in the source code the output drops.
    fn dropped_writes(&mut self, symbol: SymbolId) -> u32 {
        let scoping = self.cx.scoping;
        let counts = self.dropped_writes.get_or_insert_with(|| {
            struct Writes<'s> {
                scoping: &'s Scoping,
                counts: FxHashMap<SymbolId, u32>,
            }
            impl<'a> Visit<'a> for Writes<'_> {
                fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
                    if let Some(reference) = it.reference_id.get() {
                        let reference = self.scoping.get_reference(reference);
                        if reference.is_write()
                            && let Some(symbol) = reference.symbol_id()
                        {
                            *self.counts.entry(symbol).or_default() += 1;
                        }
                    }
                }
            }
            let mut writes = Writes {
                scoping,
                counts: FxHashMap::default(),
            };
            for expression in &self.registry.dropped {
                writes.visit_expression(expression);
            }
            writes.counts
        });
        counts.get(&symbol).copied().unwrap_or(0)
    }

    /// Whether `symbol` is initialized by the time the site constructs its props (a getter read
    /// it lazily): a parameter or a function always is; otherwise its declaration precedes the
    /// site and does not hold it (`const x = <Comp a={x.y} />` reads `x` lazily today).
    fn declared_before(&self, symbol: SymbolId, site: Span) -> bool {
        match self.declarations.get(&symbol) {
            Some(Declared::Always) => true,
            Some(Declared::At(span)) => {
                !(span.start <= site.start && site.end <= span.end) && span.start < site.start
            }
            // Not entered yet: after the site, unless a function declaration hoists it.
            None => self
                .cx
                .scoping
                .symbol_flags(symbol)
                .contains(SymbolFlags::Function),
        }
    }

    fn uid(&mut self, prefix: &str, index: fn(&mut Self) -> &mut usize) -> String {
        loop {
            let counter = index(self);
            *counter += 1;
            let name = if *counter == 1 {
                format!("{prefix}$")
            } else {
                format!("{prefix}${counter}")
            };
            if !(self.cx.taken)(&name) {
                return name;
            }
        }
    }

    /// The next `_pN` in Babel's `generateUidIdentifier("p")` order: `_p`, `_p2` … `_p9`, `_p0`,
    /// `_p1`, `_p10`, `_p11` …
    fn param_uid(&mut self) -> String {
        loop {
            let i = self.param_index;
            self.param_index += 1;
            let name = match i {
                0 => "_p".to_owned(),
                1..=8 => format!("_p{}", i + 1),
                9..=10 => format!("_p{}", i - 9),
                _ => format!("_p{}", i - 1),
            };
            if !(self.cx.taken)(&name) {
                return name;
            }
        }
    }

    fn this_slot(&self, index: usize) -> Expression<'a> {
        let ast = self.ast;
        Expression::new_computed_member_expression(
            SPAN,
            Expression::new_this_expression(SPAN, ast),
            identifier(ast, &self.symbols[index]),
            false,
            ast,
        )
    }

    /// `this.key`, or `this["a-b"]`.
    fn own(&self, key: &str) -> Expression<'a> {
        let ast = self.ast;
        let this = Expression::new_this_expression(SPAN, ast);
        if oxc_syntax::identifier::is_identifier_name(key) {
            Expression::new_static_member_expression(
                SPAN,
                this,
                IdentifierName::new(SPAN, Ident::from_str_in(key, ast), ast),
                false,
                ast,
            )
        } else {
            Expression::new_computed_member_expression(SPAN, this, string(ast, key), false, ast)
        }
    }

    // Matches on oxc's nodes fall back for every other shape; the lint is for plan enums.
    #[allow(clippy::wildcard_enum_match_arm)]
    fn assign(&self, target: Expression<'a>, value: Expression<'a>) -> Statement<'a> {
        let ast = self.ast;
        let target = match target {
            Expression::ComputedMemberExpression(member) => {
                AssignmentTarget::ComputedMemberExpression(member)
            }
            Expression::StaticMemberExpression(member) => {
                AssignmentTarget::StaticMemberExpression(member)
            }
            _ => unreachable!("the targets here are members"),
        };
        Statement::new_expression_statement(
            SPAN,
            Expression::new_assignment_expression(
                SPAN,
                AssignmentOperator::Assign,
                target,
                value,
                ast,
            ),
            ast,
        )
    }

    /// The statements a body starts with: the dev guard, one alias per capture it uses, its
    /// temps.
    fn prelude(
        &self,
        method: &MethodPlan<'a>,
        plan: &SitePlan<'a>,
        getter: bool,
    ) -> ArenaVec<'a, Statement<'a>> {
        let ast = self.ast;
        let mut out = ArenaVec::new_in(ast);
        if self.cx.dev && getter && !method.uses.is_empty() {
            // `if (!(_m$ in this)) throw new Error("…");`: names the rule when a forwarded
            // descriptor is read elsewhere.
            let test = Expression::new_unary_expression(
                SPAN,
                UnaryOperator::LogicalNot,
                Expression::new_binary_expression(
                    SPAN,
                    identifier(ast, &self.symbols[method.uses[0]]),
                    BinaryOperator::In,
                    Expression::new_this_expression(SPAN, ast),
                    ast,
                ),
                ast,
            );
            let error = Expression::new_new_expression(
                SPAN,
                identifier(ast, "Error"),
                None,
                ArenaVec::from_value_in(Argument::from(string(ast, RECEIVER_MESSAGE)), ast),
                ast,
            );
            out.push(Statement::new_if_statement(
                SPAN,
                test,
                Statement::new_throw_statement(SPAN, error, ast),
                None,
                ast,
            ));
        }
        for &index in &method.uses {
            let declarator = VariableDeclarator::new(
                SPAN,
                binding(ast, plan.captures[index].name),
                None,
                Some(self.this_slot(index)),
                false,
                ast,
            );
            out.push(Statement::VariableDeclaration(VariableDeclaration::boxed(
                SPAN,
                VariableDeclarationKind::Const,
                ArenaVec::from_value_in(declarator, ast),
                false,
                ast,
            )));
        }
        if !method.temps.is_empty() {
            out.push(var_statement(
                ast,
                ArenaVec::from_iter_in(
                    method.temps.iter().map(|name| declarator(ast, name, None)),
                    ast,
                ),
            ));
        }
        out
    }

    fn emit_site(
        &mut self,
        literal: &mut ObjectExpression<'a>,
        plan: &SitePlan<'a>,
    ) -> Expression<'a> {
        let ast = self.ast;
        while self.symbols.len() < plan.captures.len() {
            let name = self.uid("_m", |h| &mut h.symbol_index);
            self.symbols.push(name);
        }
        let ctor = self.uid("_P", |h| &mut h.ctor_index);
        let mut params: Vec<String> = Vec::new();
        let mut arguments = ArenaVec::new_in(ast);
        let mut body = ArenaVec::new_in(ast);
        let mut descriptors = ArenaVec::new_in(ast);

        for (index, capture) in plan.captures.iter().enumerate() {
            let param = self.param_uid();
            // A comment anchored at the reference would follow the argument out of the getter.
            let span = if self.cx.commented.contains(&capture.span.start) {
                SPAN
            } else {
                capture.span
            };
            let argument =
                IdentifierReference::new(span, Ident::from_str_in(capture.name, ast), ast);
            // The argument is that binding's reference: an outer site reads it as one.
            if let Binding::Source(symbol) = capture.binding {
                argument.reference_id.set(
                    self.cx
                        .scoping
                        .get_resolved_reference_ids(symbol)
                        .first()
                        .copied(),
                );
            }
            arguments.push(Argument::Identifier(oxc_allocator::Box::new_in(
                argument, ast,
            )));
            body.push(self.assign(self.this_slot(index), identifier(ast, &param)));
            params.push(param);
        }

        let properties = literal.properties.take_in(ast);
        let mut methods = plan.methods.iter();
        for property in properties {
            let ObjectPropertyKind::ObjectProperty(property) = property else {
                unreachable!("a planned object has no spread");
            };
            let property = property.unbox();
            let key = key_name(&property).expect("a planned object has plain keys");
            let getter = property.kind == PropertyKind::Get;
            if !getter && !property.method {
                let param = self.param_uid();
                arguments.push(Argument::from(property.value));
                body.push(self.assign(self.own(key), identifier(ast, &param)));
                params.push(param);
                continue;
            }
            let method = methods.next().expect("a plan for every method");
            let Expression::FunctionExpression(function) = property.value else {
                unreachable!("a planned method is a function");
            };
            let function = function.unbox();
            let mut statements = self.prelude(method, plan, getter);
            if let Some(function_body) = function.body {
                statements.extend(function_body.unbox().statements);
            }
            let function_body = FunctionBody::boxed(SPAN, ArenaVec::new_in(ast), statements, ast);
            if getter {
                let descriptor = self.uid("_d", |h| &mut h.descriptor_index);
                // A coverage pragma anchored at the getter prints ahead of the shared `get()`.
                let get_span = if self.cx.commented.contains(&property.span.start) {
                    property.span
                } else {
                    SPAN
                };
                let get = Expression::new_function_expression(
                    get_span,
                    FunctionType::FunctionExpression,
                    None,
                    false,
                    false,
                    false,
                    None,
                    None,
                    FormalParameters::boxed(
                        SPAN,
                        FormalParameterKind::UniqueFormalParameters,
                        ArenaVec::new_in(ast),
                        None,
                        ast,
                    ),
                    None,
                    Some(function_body),
                    ast,
                );
                let flag = |name: &str| {
                    ObjectPropertyKind::new_object_property(
                        SPAN,
                        PropertyKind::Init,
                        PropertyKey::new_static_identifier(
                            SPAN,
                            Ident::from_str_in(name, ast),
                            ast,
                        ),
                        Expression::new_boolean_literal(SPAN, true, ast),
                        false,
                        false,
                        ast,
                    )
                };
                let object = Expression::new_object_expression(
                    SPAN,
                    ArenaVec::from_array_in(
                        [
                            ObjectPropertyKind::new_object_property(
                                get_span,
                                PropertyKind::Init,
                                PropertyKey::new_static_identifier(
                                    SPAN,
                                    Ident::from_str_in("get", ast),
                                    ast,
                                ),
                                get,
                                true,
                                false,
                                ast,
                            ),
                            flag("enumerable"),
                            flag("configurable"),
                        ],
                        ast,
                    ),
                    ast,
                );
                descriptors.push(declarator(ast, &descriptor, Some(object)));
                let define = Expression::new_static_member_expression(
                    SPAN,
                    identifier(ast, "Object"),
                    IdentifierName::new(SPAN, Ident::from_str_in("defineProperty", ast), ast),
                    false,
                    ast,
                );
                let mut define_arguments = ArenaVec::with_capacity_in(3, ast);
                define_arguments.push(Argument::from(Expression::new_this_expression(SPAN, ast)));
                define_arguments.push(Argument::from(string(ast, key)));
                define_arguments.push(Argument::from(identifier(ast, &descriptor)));
                body.push(Statement::new_expression_statement(
                    SPAN,
                    Expression::new_call_expression(
                        SPAN,
                        define,
                        None,
                        define_arguments,
                        false,
                        ast,
                    ),
                    ast,
                ));
            } else {
                // `ref(r$) {…}`: an own data property holding a per-instance arrow (a consumer
                // calls it detached, so it cannot use `this`).
                let arrow = Expression::new_arrow_function_expression(
                    SPAN,
                    false,
                    None,
                    function.params,
                    None,
                    ArrowFunctionBody::FunctionBody(function_body),
                    ast,
                );
                body.push(self.assign(self.own(key), arrow));
            }
            self.removed.extend(method.temps.iter().copied());
        }

        if !descriptors.is_empty() {
            self.hoisted.push(var_statement(ast, descriptors));
        }
        let params = FormalParameters::boxed(
            SPAN,
            FormalParameterKind::FormalParameter,
            ArenaVec::from_iter_in(
                params.iter().map(|name| {
                    FormalParameter::new(
                        SPAN,
                        ArenaVec::new_in(ast),
                        binding(ast, name),
                        None,
                        None,
                        false,
                        None,
                        false,
                        false,
                        ast,
                    )
                }),
                ast,
            ),
            None,
            ast,
        );
        self.hoisted.push(Statement::new_function_declaration(
            SPAN,
            FunctionType::FunctionDeclaration,
            Some(BindingIdentifier::new(
                SPAN,
                Ident::from_str_in(&ctor, ast),
                ast,
            )),
            false,
            false,
            false,
            None,
            None,
            params,
            None,
            Some(FunctionBody::boxed(SPAN, ArenaVec::new_in(ast), body, ast)),
            ast,
        ));
        let prototype = |object: Expression<'a>| {
            Expression::new_static_member_expression(
                SPAN,
                object,
                IdentifierName::new(SPAN, Ident::from_str_in("prototype", ast), ast),
                false,
                ast,
            )
        };
        self.hoisted.push(self.assign(
            prototype(identifier(ast, &ctor)),
            prototype(identifier(ast, "Object")),
        ));
        Expression::new_new_expression(literal.span, identifier(ast, &ctor), None, arguments, ast)
    }
}

/// A reference in a body, in the order legacy's scan meets it.
struct Event<'a> {
    binding: Binding<'a>,
    name: &'a str,
    span: Span,
    write: bool,
}

/// One body's references, receiver uses and declarations, as the output holds them.
struct Scan<'s, 'a> {
    scoping: &'s Scoping,
    captures: &'s FxHashMap<NodeId, &'a str>,
    events: Vec<Event<'a>>,
    /// The source bindings declared inside the body.
    declared: FxHashSet<SymbolId>,
    /// The captures placed inside the body.
    placed: FxHashSet<&'a str>,
    /// The non-arrow functions around the walk inside the body: each has its own receiver.
    functions: usize,
    fallback: bool,
}

impl<'a> Scan<'_, 'a> {
    fn reference(&mut self, it: &IdentifierReference<'a>, write: bool) {
        let binding = match it.reference_id.get() {
            Some(reference) => match self.scoping.get_reference(reference).symbol_id() {
                Some(symbol) => Binding::Source(symbol),
                // A global.
                None => {
                    if it.name == "arguments" {
                        self.receiver();
                    }
                    return;
                }
            },
            None => Binding::Generated(it.name.as_str()),
        };
        self.events.push(Event {
            binding,
            name: it.name.as_str(),
            span: it.span,
            write,
        });
    }

    /// `this`, `super`, `new.target` or `arguments`: the body's own unless a function inside it
    /// has one.
    fn receiver(&mut self) {
        if self.functions == 0 {
            self.fallback = true;
        }
    }

    fn placed_in(&mut self, node: NodeId) {
        if !self.captures.is_empty()
            && let Some(name) = self.captures.get(&node)
        {
            self.placed.insert(name);
        }
    }
}

impl<'a> Visit<'a> for Scan<'_, 'a> {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        self.reference(it, false);
    }

    #[allow(clippy::wildcard_enum_match_arm)]
    fn visit_simple_assignment_target(&mut self, it: &SimpleAssignmentTarget<'a>) {
        match it {
            SimpleAssignmentTarget::AssignmentTargetIdentifier(id) => self.reference(id, true),
            _ => walk::walk_simple_assignment_target(self, it),
        }
    }

    fn visit_assignment_target_property_identifier(
        &mut self,
        it: &AssignmentTargetPropertyIdentifier<'a>,
    ) {
        self.reference(&it.binding, true);
        if let Some(init) = &it.init {
            self.visit_expression(init);
        }
    }

    fn visit_binding_identifier(&mut self, it: &BindingIdentifier<'a>) {
        if let Some(symbol) = it.symbol_id.get() {
            self.declared.insert(symbol);
        }
    }

    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        self.placed_in(it.node_id());
        self.functions += 1;
        walk::walk_function(self, it, flags);
        self.functions -= 1;
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        self.placed_in(it.node_id());
        walk::walk_arrow_function_expression(self, it);
    }

    fn visit_statement(&mut self, it: &Statement<'a>) {
        self.placed_in(it.node_id());
        walk::walk_statement(self, it);
    }

    fn visit_this_expression(&mut self, _it: &ThisExpression) {
        self.receiver();
    }

    fn visit_super(&mut self, _it: &Super) {
        self.receiver();
    }

    fn visit_new_target(&mut self, _it: &NewTarget) {
        self.receiver();
    }

    // A private name only parses inside its class body.
    fn visit_private_field_expression(&mut self, _it: &PrivateFieldExpression<'a>) {
        self.fallback = true;
    }

    fn visit_private_in_expression(&mut self, _it: &PrivateInExpression<'a>) {
        self.fallback = true;
    }

    // Types are erased before the code runs: a name there is no value the constructor can be
    // handed.
    fn visit_ts_type(&mut self, _it: &TSType<'a>) {}
    fn visit_ts_type_annotation(&mut self, _it: &TSTypeAnnotation<'a>) {}
    fn visit_ts_type_parameter_declaration(&mut self, _it: &TSTypeParameterDeclaration<'a>) {}
    fn visit_ts_type_parameter_instantiation(&mut self, _it: &TSTypeParameterInstantiation<'a>) {}
    fn visit_ts_interface_declaration(&mut self, _it: &TSInterfaceDeclaration<'a>) {}
    fn visit_ts_type_alias_declaration(&mut self, _it: &TSTypeAliasDeclaration<'a>) {}
    fn visit_ts_class_implements(&mut self, _it: &TSClassImplements<'a>) {}
}

fn identifier<'a>(ast: &AstBuilder<'a>, name: &str) -> Expression<'a> {
    Expression::new_identifier(SPAN, Ident::from_str_in(name, ast), ast)
}

fn string<'a>(ast: &AstBuilder<'a>, value: &str) -> Expression<'a> {
    Expression::new_string_literal(SPAN, Str::from_str_in(value, ast), None, ast)
}

fn binding<'a>(ast: &AstBuilder<'a>, name: &str) -> BindingPattern<'a> {
    BindingPattern::new_binding_identifier(SPAN, Ident::from_str_in(name, ast), ast)
}

fn declarator<'a>(
    ast: &AstBuilder<'a>,
    name: &str,
    init: Option<Expression<'a>>,
) -> VariableDeclarator<'a> {
    VariableDeclarator::new(SPAN, binding(ast, name), None, init, false, ast)
}

fn var_statement<'a>(
    ast: &AstBuilder<'a>,
    declarators: ArenaVec<'a, VariableDeclarator<'a>>,
) -> Statement<'a> {
    Statement::VariableDeclaration(VariableDeclaration::boxed(
        SPAN,
        VariableDeclarationKind::Var,
        declarators,
        false,
        ast,
    ))
}

/// Recorder for the props objects the pass considers (inside a function, a component's) and its
/// plan for each: the `--facts` harness checks them against legacy's planner.
#[cfg(feature = "trace")]
pub mod trace {
    use std::cell::RefCell;

    use super::{Binding, SitePlan};

    /// A considered object: its span, and its plan (captured names in order, each method's
    /// moved temps), or `None` when it keeps its literal.
    pub type Site = ((u32, u32), Option<(Vec<String>, Vec<Vec<String>>)>);

    thread_local! {
        static TRACE: RefCell<Option<Vec<Site>>> = const { RefCell::new(None) };
    }

    pub(super) fn record(span: oxc_span::Span, plan: Option<&SitePlan<'_>>) {
        TRACE.with(|trace| {
            if let Some(sites) = trace.borrow_mut().as_mut() {
                let plan = plan.map(|plan| {
                    (
                        plan.captures
                            .iter()
                            .map(|capture| match capture.binding {
                                Binding::Source(_) | Binding::Generated(_) => {
                                    capture.name.to_owned()
                                }
                            })
                            .collect(),
                        plan.methods
                            .iter()
                            .map(|method| method.temps.iter().map(|t| (*t).to_owned()).collect())
                            .collect(),
                    )
                });
                sites.push(((span.start, span.end), plan));
            }
        });
    }

    /// Runs `run` and returns every object the pass considered.
    pub fn capture<T>(run: impl FnOnce() -> T) -> (T, Vec<Site>) {
        TRACE.with(|trace| *trace.borrow_mut() = Some(Vec::new()));
        let result = run();
        let sites = TRACE.with(|trace| trace.borrow_mut().take().unwrap_or_default());
        (result, sites)
    }
}
