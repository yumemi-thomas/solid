//! What the refresh (solid-refresh HMR) pass registers, decided on the untouched tree.
//!
//! - **Mode.** The first `@refresh skip` or `@refresh reload` comment in the file wins. A module
//!   that renders `<html>`, `<head>` or `<body>` reloads too (#3151): a document shell cannot be
//!   hot-swapped.
//! - **Render calls.** `render()`/`hydrate()` from `@solidjs/web`, called as an expression
//!   statement whose every ancestor is a statement, get a `hot.dispose` cleanup.
//! - **Registrations.** Top-level components and `createContext()` results, wrapped in
//!   `$$component(...)`:
//!   - `function` declarations named like a component (capitalized, sync, not a generator, at
//!     most one parameter), unless a same-name value binding or a write to the binding means
//!     TypeScript declaration merging (solid-refresh#76);
//!   - declarators named like a component whose init is such an arrow or function expression;
//!   - declarators whose init is `createContext(...)` from `solid-js`;
//!   - declarators whose init is a call, tagged template or `new`, when the binding is rendered as
//!     a JSX tag in this module or the declaration carries a `@refresh component` comment (#3090).
//!
//!   With signatures on, each component carries the xxHash32 of its Babel-printed code and the
//!   module-scope and global names it reads (`dependencies`).

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::{ScopeFlags, ScopeId, Scoping, SymbolFlags};
use oxc_span::GetSpan;
use oxc_syntax::{node::NodeId, symbol::SymbolId};
use rustc_hash::{FxHashMap, FxHashSet};
use solid_kernel::hash::xxhash32;
use solid_syntax::{Module, babel};

/// The refresh pass options that change what analysis has to find.
#[derive(Clone, Copy, Debug)]
pub struct RefreshOptions {
    /// `fixRender`: find the render calls to clean up.
    pub render_fix: bool,
    /// `granular`: sign components and list their dependencies.
    pub signatures: bool,
}

impl Default for RefreshOptions {
    fn default() -> Self {
        Self {
            render_fix: true,
            signatures: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshMode {
    /// `@refresh skip`: the module is left alone.
    Skip,
    /// `@refresh reload` or a document shell: decline hot updates, fix render calls, register
    /// nothing.
    Reload,
    /// Register components and accept hot updates.
    Register,
}

pub struct RefreshFacts {
    pub mode: RefreshMode,
    /// The `ExpressionStatement`s of the render calls to clean up.
    pub render_calls: FxHashSet<NodeId>,
    /// Keyed by the component `Function` or by the `VariableDeclarator`.
    pub registrations: FxHashMap<NodeId, Registration>,
}

pub enum Registration {
    /// A top-level `function` declaration: hoisted to the top of the module, then rewritten
    /// into a `const` holding the wrapped function expression.
    Function(Component),
    /// A declarator whose init, TypeScript wrappers dropped, is wrapped.
    Declarator(Component),
    /// A declarator whose `createContext()` init is wrapped, without metadata.
    Context,
}

pub struct Component {
    /// The source offset `location` points at.
    pub start: u32,
    /// `None` without signatures.
    pub signature: Option<Signature>,
    /// Module-scope and global names the component reads, in first-seen order.
    pub dependencies: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signature {
    /// xxHash32 of the component printed by `solid_syntax::babel`.
    Hash(u32),
    /// The component contains render calls that the pass rewrites before it wraps the
    /// component, and the signature is of the rewritten code: the pass prints it then.
    AfterRenderFix,
}

impl RefreshFacts {
    fn new(mode: RefreshMode) -> Self {
        Self {
            mode,
            render_calls: FxHashSet::default(),
            registrations: FxHashMap::default(),
        }
    }
}

pub(crate) fn analyze(
    module: &Module<'_>,
    scoping: &Scoping,
    options: &RefreshOptions,
) -> RefreshFacts {
    let program = &module.program;
    let source = module.source();
    let mut mode = RefreshMode::Register;
    for comment in &program.comments {
        match comment.content_span().source_text(source).trim() {
            "@refresh skip" => return RefreshFacts::new(RefreshMode::Skip),
            "@refresh reload" => {
                mode = RefreshMode::Reload;
                break;
            }
            _ => {}
        }
    }

    let imports = Imports::collect(program, scoping);
    let mut facts = RefreshFacts::new(mode);
    // Top-level functions with a render call inside: their signature is of the fixed code.
    let mut fixed_functions = FxHashSet::default();
    if options.render_fix && !imports.is_empty() {
        for statement in &program.body {
            let before = facts.render_calls.len();
            render_calls(statement, &mut |statement| {
                if let Some(call) = unwrap_call(&statement.expression)
                    && imports.resolves_to(&call.callee, Callee::Render)
                {
                    facts.render_calls.insert(statement.node_id());
                }
            });
            if facts.render_calls.len() > before
                && let Some(function) = top_level_function(statement)
            {
                fixed_functions.insert(function.node_id());
            }
        }
    }
    if mode == RefreshMode::Reload {
        return facts;
    }

    let analysis = Analysis {
        module,
        merged: merged_functions(program, scoping),
    };
    let mut decided = analysis.declarators(&imports);

    let mut scan = TagScan {
        scoping,
        candidates: &decided.candidates,
        hits: FxHashSet::default(),
        document_shell: false,
    };
    scan.visit_program(program);
    if scan.document_shell {
        facts.mode = RefreshMode::Reload;
        return facts;
    }
    for symbol in scan.hits {
        let declarator = decided.candidates[&symbol];
        decided.kinds.insert(declarator, DeclaratorKind::Registered);
        decided.registered.insert(symbol);
    }

    let signatures = options.signatures;
    let root = scoping.root_scope_id();
    for statement in &program.body {
        if let Some(function) = top_level_function(statement) {
            if analysis.wrappable(function) {
                let signature = signatures.then(|| {
                    if fixed_functions.contains(&function.node_id()) {
                        Signature::AfterRenderFix
                    } else {
                        let printed = babel::print_function_as_expression(
                            source,
                            &program.comments,
                            function,
                        );
                        Signature::Hash(xxhash32(printed.as_bytes(), 0))
                    }
                });
                let dependencies = if signatures {
                    let mut collector = ForeignBindings::new(scoping, root, None);
                    collector.visit_function(function, ScopeFlags::Function);
                    collector.names
                } else {
                    Vec::new()
                };
                let component = Component {
                    start: function.span.start,
                    signature,
                    dependencies,
                };
                facts
                    .registrations
                    .insert(function.node_id(), Registration::Function(component));
            }
            continue;
        }
        let declaration = match statement {
            Statement::VariableDeclaration(declaration) => declaration,
            Statement::ExportDeclaration(export) => match &export.declaration {
                Declaration::VariableDeclaration(declaration) => declaration,
                _ => continue,
            },
            _ => continue,
        };
        for declarator in &declaration.declarations {
            let Some(kind) = decided.kinds.get(&declarator.node_id()) else {
                continue;
            };
            let init = declarator
                .init
                .as_ref()
                .expect("decided declarators have an init");
            let registration = match kind {
                DeclaratorKind::Context => Registration::Context,
                DeclaratorKind::Function | DeclaratorKind::Registered => {
                    let component = unwrap_expression(init);
                    let signature = signatures.then(|| {
                        let printed = babel::print_component(source, &program.comments, component);
                        Signature::Hash(xxhash32(printed.as_bytes(), 0))
                    });
                    let dependencies = if signatures {
                        // Same-module registrations are excluded from a registered call's
                        // dependencies: their proxy identity changes on every re-execution while
                        // edits propagate through the proxy chain.
                        let exclude =
                            (*kind == DeclaratorKind::Registered).then_some(&decided.registered);
                        let mut collector = ForeignBindings::new(scoping, root, exclude);
                        collector.visit_expression(init);
                        collector.names
                    } else {
                        Vec::new()
                    };
                    Registration::Declarator(Component {
                        start: component.span().start,
                        signature,
                        dependencies,
                    })
                }
            };
            facts
                .registrations
                .insert(declarator.node_id(), registration);
        }
    }
    facts
}

// --- Recognized imports ----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Callee {
    Render,
    Context,
}

/// The helpers the pass recognizes, per source module.
fn definitions(source: &str) -> &'static [(&'static str, Callee)] {
    match source {
        "@solidjs/web" => &[("render", Callee::Render), ("hydrate", Callee::Render)],
        "solid-js" | "solid-js/web" => &[("createContext", Callee::Context)],
        _ => &[],
    }
}

struct Imports<'s> {
    scoping: &'s Scoping,
    /// `import { render } from "@solidjs/web"`.
    named: FxHashMap<SymbolId, Callee>,
    /// `import * as web from "@solidjs/web"`.
    namespaces: FxHashMap<SymbolId, &'static [(&'static str, Callee)]>,
}

impl<'s> Imports<'s> {
    fn collect(program: &Program<'_>, scoping: &'s Scoping) -> Self {
        let mut imports = Self {
            scoping,
            named: FxHashMap::default(),
            namespaces: FxHashMap::default(),
        };
        for statement in &program.body {
            let Statement::ImportDeclaration(import) = statement else {
                continue;
            };
            if import.import_kind.is_type() {
                continue;
            }
            let Some(source) = import.source.value.as_str() else {
                continue;
            };
            let definitions = definitions(source);
            if definitions.is_empty() {
                continue;
            }
            for specifier in import.specifiers.iter().flatten() {
                match specifier {
                    ImportDeclarationSpecifier::ImportSpecifier(specifier) => {
                        if specifier.import_kind.is_type() {
                            continue;
                        }
                        let imported = specifier.imported.name();
                        if let Some((_, callee)) = definitions
                            .iter()
                            .find(|(name, _)| *name == imported.as_str())
                            && let Some(symbol) = specifier.local.symbol_id.get()
                        {
                            imports.named.insert(symbol, *callee);
                        }
                    }
                    ImportDeclarationSpecifier::ImportNamespaceSpecifier(specifier) => {
                        if let Some(symbol) = specifier.local.symbol_id.get() {
                            imports.namespaces.insert(symbol, definitions);
                        }
                    }
                    // None of the recognized helpers is a default export.
                    ImportDeclarationSpecifier::ImportDefaultSpecifier(_) => {}
                }
            }
        }
        imports
    }

    fn is_empty(&self) -> bool {
        self.named.is_empty() && self.namespaces.is_empty()
    }

    fn symbol(&self, identifier: &IdentifierReference<'_>) -> Option<SymbolId> {
        let reference = identifier.reference_id.get()?;
        self.scoping.get_reference(reference).symbol_id()
    }

    /// `render(...)` or `web.render(...)`, TypeScript wrappers looked through.
    fn resolves_to(&self, callee: &Expression<'_>, wanted: Callee) -> bool {
        match unwrap_expression(callee) {
            Expression::Identifier(identifier) => self
                .symbol(identifier)
                .is_some_and(|symbol| self.named.get(&symbol) == Some(&wanted)),
            Expression::StaticMemberExpression(member) => {
                let Expression::Identifier(object) = unwrap_expression(&member.object) else {
                    return false;
                };
                let Some(definitions) = self
                    .symbol(object)
                    .and_then(|symbol| self.namespaces.get(&symbol))
                else {
                    return false;
                };
                definitions.iter().any(|(name, callee)| {
                    *callee == wanted && *name == member.property.name.as_str()
                })
            }
            _ => false,
        }
    }
}

// --- Render calls ----------------------------------------------------------------------------

/// The expression statements under `statement` whose every ancestor is a statement, in the
/// order the pass visits them.
fn render_calls<'p, 'a>(
    statement: &'p Statement<'a>,
    found: &mut dyn FnMut(&'p ExpressionStatement<'a>),
) {
    fn all<'p, 'a>(
        statements: &'p [Statement<'a>],
        found: &mut dyn FnMut(&'p ExpressionStatement<'a>),
    ) {
        for statement in statements {
            render_calls(statement, found);
        }
    }
    match statement {
        Statement::ExpressionStatement(statement) => found(statement),
        Statement::BlockStatement(block) => all(&block.body, found),
        Statement::IfStatement(statement) => {
            render_calls(&statement.consequent, found);
            if let Some(alternate) = &statement.alternate {
                render_calls(alternate, found);
            }
        }
        Statement::ForStatement(statement) => render_calls(&statement.body, found),
        Statement::ForInStatement(statement) => render_calls(&statement.body, found),
        Statement::ForOfStatement(statement) => render_calls(&statement.body, found),
        Statement::WhileStatement(statement) => render_calls(&statement.body, found),
        Statement::DoWhileStatement(statement) => render_calls(&statement.body, found),
        Statement::LabeledStatement(statement) => render_calls(&statement.body, found),
        Statement::TryStatement(statement) => {
            all(&statement.block.body, found);
            if let Some(handler) = &statement.handler {
                all(&handler.body.body, found);
            }
            if let Some(finalizer) = &statement.finalizer {
                all(&finalizer.body, found);
            }
        }
        Statement::SwitchStatement(statement) => {
            for case in &statement.cases {
                all(&case.consequent, found);
            }
        }
        Statement::FunctionDeclaration(_)
        | Statement::ExportDeclaration(_)
        | Statement::ExportDefaultDeclaration(_) => {
            if let Some(body) = top_level_function(statement).and_then(|f| f.body.as_ref()) {
                all(&body.statements, found);
            }
        }
        _ => {}
    }
}

/// `function F`, `export function F` or `export default function F`.
fn top_level_function<'p, 'a>(statement: &'p Statement<'a>) -> Option<&'p Function<'a>> {
    match statement {
        Statement::FunctionDeclaration(function) => Some(function),
        Statement::ExportDeclaration(export) => match &export.declaration {
            Declaration::FunctionDeclaration(function) => Some(function),
            _ => None,
        },
        Statement::ExportDefaultDeclaration(export) => match &export.declaration {
            ExportDefaultDeclarationKind::FunctionDeclaration(function) => Some(function),
            _ => None,
        },
        _ => None,
    }
}

// --- Registrations ---------------------------------------------------------------------------

struct Analysis<'m, 'a> {
    module: &'m Module<'a>,
    /// Component functions left alone because of declaration merging.
    merged: FxHashSet<NodeId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeclaratorKind {
    /// A component-named arrow or function expression.
    Function,
    Context,
    /// A call-shaped init with evidence or a pragma.
    Registered,
}

/// What the top-level declarators are, before the JSX tag scan adds evidence.
struct Declarators {
    kinds: FxHashMap<NodeId, DeclaratorKind>,
    /// Call-shaped declarators that register if rendered as a JSX tag, by binding. A
    /// redeclared binding keeps its last declarator.
    candidates: FxHashMap<SymbolId, NodeId>,
    /// Every binding this module registers (wrappable `function` declarations not exported as
    /// default, component declarators, contexts, registered calls).
    registered: FxHashSet<SymbolId>,
}

impl Analysis<'_, '_> {
    /// A component function rewritten into a `const` (and hoisted first).
    fn wrappable(&self, function: &Function<'_>) -> bool {
        function_is_component(function) && !self.merged.contains(&function.node_id())
    }

    fn declarators(&self, imports: &Imports<'_>) -> Declarators {
        let mut decided = Declarators {
            kinds: FxHashMap::default(),
            candidates: FxHashMap::default(),
            registered: FxHashSet::default(),
        };
        for statement in &self.module.program.body {
            let (statement_start, declaration) = match statement {
                Statement::VariableDeclaration(declaration) => {
                    (declaration.span.start, &**declaration)
                }
                Statement::ExportDeclaration(export) => match &export.declaration {
                    Declaration::VariableDeclaration(declaration) => {
                        (export.span.start, &**declaration)
                    }
                    Declaration::FunctionDeclaration(function) => {
                        self.register_function(function, &mut decided);
                        continue;
                    }
                    _ => continue,
                },
                Statement::FunctionDeclaration(function) => {
                    self.register_function(function, &mut decided);
                    continue;
                }
                _ => continue,
            };
            for declarator in &declaration.declarations {
                let BindingPattern::BindingIdentifier(id) = &declarator.id else {
                    continue;
                };
                let Some(init) = &declarator.init else {
                    continue;
                };
                let symbol = id.symbol_id.get();
                let kind = if is_componentish(id.name.as_str())
                    && unwrap_component_function(init).is_some()
                {
                    DeclaratorKind::Function
                } else if !imports.is_empty()
                    && unwrap_call(init)
                        .is_some_and(|call| imports.resolves_to(&call.callee, Callee::Context))
                {
                    DeclaratorKind::Context
                } else if !matches!(
                    unwrap_expression(init),
                    Expression::CallExpression(_)
                        | Expression::TaggedTemplateExpression(_)
                        | Expression::NewExpression(_)
                ) {
                    continue;
                } else if self.has_component_pragma(statement_start, declarator.span.end) {
                    DeclaratorKind::Registered
                } else {
                    if let Some(symbol) = symbol {
                        decided.candidates.insert(symbol, declarator.node_id());
                    }
                    continue;
                };
                decided.kinds.insert(declarator.node_id(), kind);
                decided.registered.extend(symbol);
            }
        }
        decided
    }

    fn register_function(&self, function: &Function<'_>, decided: &mut Declarators) {
        if self.wrappable(function)
            && let Some(symbol) = function.id.as_ref().and_then(|id| id.symbol_id.get())
        {
            decided.registered.insert(symbol);
        }
    }

    /// `@refresh component`, unlike the file pragmas, belongs to one declaration: a leading
    /// comment on the statement, or any comment from the statement's start to the end of the
    /// declarator (`const Badge = /* @refresh component */ styled...`).
    fn has_component_pragma(&self, statement_start: u32, declarator_end: u32) -> bool {
        let source = self.module.source();
        self.module.comments().iter().any(|comment| {
            let attached = (comment.position == CommentPosition::Leading
                && comment.attached_to == statement_start)
                || (comment.span.start >= statement_start && comment.span.end <= declarator_end);
            if !attached {
                return false;
            }
            let text = comment.span.source_text(source);
            let content = if comment.kind == CommentKind::Line {
                text.trim_start_matches("//")
            } else {
                text.trim_start_matches("/*").trim_end_matches("*/")
            };
            content.trim() == "@refresh component"
        })
    }
}

/// solid-refresh#76 / vite-plugin-solid#145: rewriting `function A() {}` into `const A = ...`
/// breaks TypeScript declaration merging (`namespace A` beside `function A`, which esbuild
/// rejects next to a `const`). A component function is left alone when a top-level value
/// binding shares its name (namespace, enum, class, variable or another function), or when the
/// module writes to its binding (what a stripped namespace compiles to). Type-only and ambient
/// declarations are erased by the TypeScript strip and do not count.
fn merged_functions(program: &Program<'_>, scoping: &Scoping) -> FxHashSet<NodeId> {
    // (name, binding start) of every top-level value binding.
    let mut bindings: Vec<(&str, u32)> = Vec::new();
    let mut candidates: Vec<&Function<'_>> = Vec::new();
    for statement in &program.body {
        match statement {
            Statement::ExportDeclaration(export) => {
                merge_bindings(&export.declaration, &mut bindings, &mut candidates);
            }
            Statement::ExportDefaultDeclaration(export) => {
                if let ExportDefaultDeclarationKind::FunctionDeclaration(function) =
                    &export.declaration
                {
                    merge_function(function, &mut bindings, &mut candidates);
                }
            }
            other => {
                if let Some(declaration) = other.as_declaration() {
                    merge_bindings(declaration, &mut bindings, &mut candidates);
                }
            }
        }
    }
    let mut merged = FxHashSet::default();
    for function in candidates {
        let id = function.id.as_ref().expect("candidates are named");
        let has_sibling = bindings
            .iter()
            .any(|&(name, start)| name == id.name.as_str() && start != id.span.start);
        let has_write = id.symbol_id.get().is_some_and(|symbol| {
            scoping
                .get_resolved_references(symbol)
                .any(oxc_semantic::Reference::is_write)
        });
        if has_sibling || has_write {
            merged.insert(function.node_id());
        }
    }
    merged
}

fn merge_bindings<'p, 'a>(
    declaration: &'p Declaration<'a>,
    bindings: &mut Vec<(&'p str, u32)>,
    candidates: &mut Vec<&'p Function<'a>>,
) {
    match declaration {
        Declaration::FunctionDeclaration(function) => {
            merge_function(function, bindings, candidates);
        }
        Declaration::VariableDeclaration(declaration) if !declaration.declare => {
            for declarator in &declaration.declarations {
                binding_names(&declarator.id, bindings);
            }
        }
        Declaration::ClassDeclaration(class) if !class.declare => {
            if let Some(id) = &class.id {
                bindings.push((id.name.as_str(), id.span.start));
            }
        }
        Declaration::TSEnumDeclaration(declaration) if !declaration.declare => {
            bindings.push((declaration.id.name.as_str(), declaration.id.span.start));
        }
        // Any non-ambient `namespace A` counts, even one whose body turns out type-only: not
        // wrapping is always safe.
        Declaration::TSNamespaceDeclaration(declaration) if !declaration.declare => {
            bindings.push((declaration.id.name.as_str(), declaration.id.span.start));
        }
        _ => {}
    }
}

fn merge_function<'p, 'a>(
    function: &'p Function<'a>,
    bindings: &mut Vec<(&'p str, u32)>,
    candidates: &mut Vec<&'p Function<'a>>,
) {
    let Some(id) = &function.id else { return };
    // Ambient declarations and overload signatures bind nothing.
    if function.declare || function.body.is_none() {
        return;
    }
    bindings.push((id.name.as_str(), id.span.start));
    if function_is_component(function) {
        candidates.push(function);
    }
}

fn binding_names<'p>(pattern: &'p BindingPattern<'_>, bindings: &mut Vec<(&'p str, u32)>) {
    match pattern {
        BindingPattern::BindingIdentifier(id) => bindings.push((id.name.as_str(), id.span.start)),
        BindingPattern::ObjectPattern(object) => {
            for property in &object.properties {
                binding_names(&property.value, bindings);
            }
            if let Some(rest) = &object.rest {
                binding_names(&rest.argument, bindings);
            }
        }
        BindingPattern::ArrayPattern(array) => {
            for element in array.elements.iter().flatten() {
                binding_names(element, bindings);
            }
            if let Some(rest) = &array.rest {
                binding_names(&rest.argument, bindings);
            }
        }
        BindingPattern::AssignmentPattern(assignment) => binding_names(&assignment.left, bindings),
    }
}

// --- Shapes ----------------------------------------------------------------------------------

fn is_componentish(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

fn parameter_count(params: &FormalParameters<'_>) -> usize {
    params.items.len() + usize::from(params.rest.is_some())
}

/// A component-named function declaration with a body (bodiless ones are ambient declarations
/// or overload signatures), not async or a generator, with at most one parameter.
fn function_is_component(function: &Function<'_>) -> bool {
    let Some(id) = &function.id else {
        return false;
    };
    !function.declare
        && function.body.is_some()
        && is_componentish(id.name.as_str())
        && !function.generator
        && !function.r#async
        && parameter_count(&function.params) < 2
}

/// Babel's `unwrapNode` through TypeScript wrappers and parentheses.
fn unwrap_expression<'p, 'a>(expression: &'p Expression<'a>) -> &'p Expression<'a> {
    match expression {
        Expression::TSAsExpression(inner) => unwrap_expression(&inner.expression),
        Expression::TSSatisfiesExpression(inner) => unwrap_expression(&inner.expression),
        Expression::TSNonNullExpression(inner) => unwrap_expression(&inner.expression),
        Expression::TSTypeAssertion(inner) => unwrap_expression(&inner.expression),
        Expression::TSInstantiationExpression(inner) => unwrap_expression(&inner.expression),
        Expression::ParenthesizedExpression(inner) => unwrap_expression(&inner.expression),
        other => other,
    }
}

fn unwrap_call<'p, 'a>(expression: &'p Expression<'a>) -> Option<&'p CallExpression<'a>> {
    match unwrap_expression(expression) {
        Expression::CallExpression(call) => Some(call),
        _ => None,
    }
}

/// A sync arrow, or a sync non-generator function expression, with at most one parameter.
fn unwrap_component_function<'p, 'a>(expression: &'p Expression<'a>) -> Option<&'p Expression<'a>> {
    let unwrapped = unwrap_expression(expression);
    let component = match unwrapped {
        Expression::ArrowFunctionExpression(arrow) => {
            !arrow.r#async && parameter_count(&arrow.params) < 2
        }
        Expression::FunctionExpression(function) => {
            !function.generator && !function.r#async && parameter_count(&function.params) < 2
        }
        _ => false,
    };
    component.then_some(unwrapped)
}

// --- Whole-module scans ----------------------------------------------------------------------

/// Document-shell tags, and JSX tags that render a call-shaped candidate binding. Resolution is
/// scope-aware (a shadowing local is another symbol), and only identifier tags count: a member
/// tag renders the property, not the root.
struct TagScan<'s> {
    scoping: &'s Scoping,
    candidates: &'s FxHashMap<SymbolId, NodeId>,
    hits: FxHashSet<SymbolId>,
    document_shell: bool,
}

impl<'a> Visit<'a> for TagScan<'_> {
    fn visit_jsx_element_name(&mut self, name: &JSXElementName<'a>) {
        match name {
            JSXElementName::Identifier(identifier) => {
                if matches!(identifier.name.as_str(), "html" | "head" | "body") {
                    self.document_shell = true;
                }
            }
            JSXElementName::IdentifierReference(identifier) if !self.candidates.is_empty() => {
                if let Some(symbol) = identifier
                    .reference_id
                    .get()
                    .and_then(|id| self.scoping.get_reference(id).symbol_id())
                    && self.candidates.contains_key(&symbol)
                {
                    self.hits.insert(symbol);
                }
            }
            _ => {}
        }
        walk::walk_jsx_element_name(self, name);
    }
}

/// Babel's `getForeignBindings`: identifiers read in a component that resolve to the module
/// scope or to nothing (globals), outside TypeScript types. Assignment targets are not reads.
/// A JSX member tag counts its root; a plain JSX tag counts only when it resolves to an import
/// (an imported component's identity changes exactly when its module changes; a same-module
/// one would remount on every edit).
struct ForeignBindings<'s, 'a> {
    scoping: &'s Scoping,
    root: ScopeId,
    exclude: Option<&'s FxHashSet<SymbolId>>,
    seen: FxHashSet<&'a str>,
    names: Vec<String>,
}

impl<'s, 'a> ForeignBindings<'s, 'a> {
    fn new(scoping: &'s Scoping, root: ScopeId, exclude: Option<&'s FxHashSet<SymbolId>>) -> Self {
        Self {
            scoping,
            root,
            exclude,
            seen: FxHashSet::default(),
            names: Vec::new(),
        }
    }

    fn symbol(&self, identifier: &IdentifierReference<'_>) -> Option<SymbolId> {
        let reference = identifier.reference_id.get()?;
        self.scoping.get_reference(reference).symbol_id()
    }

    fn record(&mut self, identifier: &IdentifierReference<'a>) {
        let foreign = match self.symbol(identifier) {
            None => true,
            Some(symbol) => {
                if self
                    .exclude
                    .is_some_and(|exclude| exclude.contains(&symbol))
                {
                    return;
                }
                // Components are top-level: outside the component is the module scope.
                self.scoping.symbol_scope_id(symbol) == self.root
            }
        };
        let name = identifier.name.as_str();
        if foreign && self.seen.insert(name) {
            self.names.push(name.to_owned());
        }
    }
}

impl<'a> Visit<'a> for ForeignBindings<'_, 'a> {
    fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
        self.record(identifier);
    }

    fn visit_assignment_target(&mut self, target: &AssignmentTarget<'a>) {
        if !matches!(target, AssignmentTarget::AssignmentTargetIdentifier(_)) {
            walk::walk_assignment_target(self, target);
        }
    }

    fn visit_jsx_element_name(&mut self, name: &JSXElementName<'a>) {
        match name {
            JSXElementName::MemberExpression(member) => {
                let mut object = &member.object;
                loop {
                    match object {
                        JSXMemberExpressionObject::MemberExpression(inner) => {
                            object = &inner.object;
                        }
                        JSXMemberExpressionObject::IdentifierReference(identifier) => {
                            self.record(identifier);
                            break;
                        }
                        JSXMemberExpressionObject::ThisExpression(_) => break,
                    }
                }
            }
            JSXElementName::IdentifierReference(identifier) => {
                // Type-only imports are erased and must not become dependencies; a local
                // shadowing an import is another symbol.
                let imported = self.symbol(identifier).is_some_and(|symbol| {
                    self.scoping
                        .symbol_flags(symbol)
                        .contains(SymbolFlags::Import)
                });
                if imported {
                    self.record(identifier);
                }
            }
            _ => {}
        }
    }

    fn visit_ts_type(&mut self, _: &TSType<'a>) {}
    fn visit_ts_type_annotation(&mut self, _: &TSTypeAnnotation<'a>) {}
    fn visit_ts_type_parameter_declaration(&mut self, _: &TSTypeParameterDeclaration<'a>) {}
    fn visit_ts_type_parameter_instantiation(&mut self, _: &TSTypeParameterInstantiation<'a>) {}
}
