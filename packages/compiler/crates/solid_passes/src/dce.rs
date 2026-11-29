//! Removes the bindings the client build's replaced server functions orphaned, and what those
//! removals orphan in turn, on the tree.
//!
//! Each round removes every candidate binding with no read left, then counts what the removed
//! code read off its symbols and makes the names it referenced candidates, until a round
//! changes nothing. The counts start from [`DceFacts`] (the transformed tree, counted on the
//! original) and are kept up to date by hand: there is no second semantic analysis and no
//! printing in between, and the one final print maps every kept node to the source.

use oxc_allocator::Vec as ArenaVec;
use oxc_ast::{ast::*, builder::AstBuilder};
use oxc_ast_visit::{Visit, VisitMut, walk, walk_mut};
use oxc_semantic::Scoping;
use oxc_span::SPAN;
use oxc_syntax::{node::NodeId, scope::ScopeFlags, symbol::SymbolId};
use rustc_hash::{FxHashMap, FxHashSet};
use solid_semantic::dce::{DceFacts, Removal};

/// A binding the server-function pass generated, which the facts know nothing about: the
/// `createServerReference` import, read once by each reference.
pub(crate) struct Generated<'g> {
    pub name: &'g str,
    pub reads: u32,
}

/// What removal knows between rounds.
struct State<'n, 'f> {
    scoping: &'f Scoping,
    facts: &'f DceFacts,
    candidates: FxHashSet<&'n str>,
    reads: Vec<u32>,
    /// Declaring nodes already removed, directly or inside removed code.
    removed: FxHashSet<NodeId>,
    generated: Generated<'n>,
}

/// One round's removals.
#[derive(Default)]
struct Removals {
    /// Declarators, import specifiers and class declarations.
    nodes: FxHashSet<NodeId>,
    /// Bubbled function declarations: their symbol, and the declaring function.
    bubbled: FxHashMap<SymbolId, NodeId>,
    /// Bindings inside patterns, removed element by element.
    patterns: FxHashSet<SymbolId>,
    generated_import: bool,
}

impl Removals {
    fn is_empty(&self) -> bool {
        self.nodes.is_empty()
            && self.bubbled.is_empty()
            && self.patterns.is_empty()
            && !self.generated_import
    }
}

pub(crate) fn remove_orphans<'a: 'n, 'n>(
    program: &mut Program<'a>,
    ast: &'n AstBuilder<'a>,
    scoping: &'n Scoping,
    facts: &'n DceFacts,
    generated: Generated<'n>,
) {
    let mut state = State {
        scoping,
        facts,
        candidates: facts.orphans.iter().map(String::as_str).collect(),
        reads: facts.reads.clone(),
        removed: FxHashSet::default(),
        generated,
    };
    loop {
        let removals = state.removals();
        if removals.is_empty() {
            return;
        }
        let mut remover = Remover {
            state: &mut state,
            removals,
            ast,
            changed: false,
        };
        remover.visit_program(program);
        // A removal no supported position holds would be asked for again forever.
        if !remover.changed {
            return;
        }
    }
}

impl State<'_, '_> {
    /// Candidates with no read left whose declaration can go. A top-level exported name stays:
    /// exports are reads from outside.
    fn removals(&self) -> Removals {
        let scoping = self.scoping;
        let root = scoping.root_scope_id();
        let mut removals = Removals::default();
        for symbol in scoping.symbol_ids() {
            let name = scoping.symbol_name(symbol);
            if self.reads[symbol.index()] > 0
                || !self.candidates.contains(name)
                || (scoping.symbol_scope_id(symbol) == root && self.facts.exported.contains(name))
            {
                continue;
            }
            // The declaration a fresh analysis would see: the first one still in the tree.
            let Some(node) = scoping
                .symbol_declarations(symbol)
                .find(|node| !self.removed.contains(node))
            else {
                continue;
            };
            match self.facts.declarations.get(&node) {
                Some(Removal::Declarator | Removal::Import | Removal::Class) => {
                    removals.nodes.insert(node);
                }
                Some(Removal::Function) => {
                    removals.bubbled.insert(symbol, node);
                }
                Some(Removal::Pattern) => {
                    removals.patterns.insert(symbol);
                }
                Some(Removal::LoopBinding) | None => {}
            }
        }
        removals.generated_import =
            self.generated.reads == 0 && self.candidates.contains(self.generated.name);
        removals
    }
}

/// Accounts for removed code: what it referenced becomes a candidate and is read once less, and
/// the declarations inside it are gone.
struct Removed<'s, 'n, 'f> {
    state: &'s mut State<'n, 'f>,
}

impl<'a: 'n, 'n> Visit<'a> for Removed<'_, 'n, '_> {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        let state = &mut *self.state;
        state.candidates.insert(it.name.as_str());
        match it.reference_id.get() {
            Some(reference_id) => {
                if state.facts.self_references.contains(&reference_id) {
                    return;
                }
                let reference = state.scoping.get_reference(reference_id);
                if reference.is_read()
                    && let Some(symbol) = reference.symbol_id()
                {
                    let reads = &mut state.reads[symbol.index()];
                    *reads = reads.saturating_sub(1);
                }
            }
            None => {
                if it.name == state.generated.name {
                    state.generated.reads = state.generated.reads.saturating_sub(1);
                }
            }
        }
    }

    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        self.state.removed.insert(it.node_id());
        walk::walk_variable_declarator(self, it);
    }

    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        self.state.removed.insert(it.node_id());
        walk::walk_function(self, it, flags);
    }

    fn visit_class(&mut self, it: &Class<'a>) {
        self.state.removed.insert(it.node_id());
        walk::walk_class(self, it);
    }
}

struct Remover<'s, 'n, 'f, 'a> {
    state: &'s mut State<'n, 'f>,
    removals: Removals,
    ast: &'f AstBuilder<'a>,
    /// Whether this round changed the tree.
    changed: bool,
}

impl<'a: 'n, 'n, 'f> Remover<'_, 'n, 'f, 'a> {
    fn account(&mut self) -> Removed<'_, 'n, 'f> {
        Removed { state: self.state }
    }

    fn removes_declarator(&mut self, declarator: &VariableDeclarator<'_>) -> bool {
        if declarator.node_id() != NodeId::DUMMY {
            return self.removals.nodes.contains(&declarator.node_id());
        }
        // A bubbled declaration's generated `const`, which binds the declaration's symbol.
        let BindingPattern::BindingIdentifier(id) = &declarator.id else {
            return false;
        };
        let Some(&function) = id
            .symbol_id
            .get()
            .and_then(|symbol| self.removals.bubbled.get(&symbol))
        else {
            return false;
        };
        self.state.removed.insert(function);
        true
    }

    /// Prunes removed bindings out of a pattern. Returns whether nothing is left of it, for
    /// the parent to remove (defaults and computed keys go with their element).
    fn prune_pattern(&mut self, pattern: &mut BindingPattern<'a>) -> bool {
        match pattern {
            BindingPattern::BindingIdentifier(id) => id
                .symbol_id
                .get()
                .is_some_and(|symbol| self.removals.patterns.contains(&symbol)),
            BindingPattern::AssignmentPattern(assignment) => {
                if !self.prune_pattern(&mut assignment.left) {
                    return false;
                }
                self.account().visit_expression(&assignment.right);
                true
            }
            BindingPattern::ObjectPattern(object) => {
                let mut index = 0;
                while index < object.properties.len() {
                    if self.prune_pattern(&mut object.properties[index].value) {
                        let removed = object.properties.remove(index);
                        self.account().visit_binding_property(&removed);
                        self.changed = true;
                    } else {
                        index += 1;
                    }
                }
                if let Some(rest) = &mut object.rest
                    && self.prune_pattern(&mut rest.argument)
                {
                    object.rest = None;
                    self.changed = true;
                }
                object.properties.is_empty() && object.rest.is_none()
            }
            BindingPattern::ArrayPattern(array) => {
                for element in array.elements.iter_mut() {
                    if let Some(pattern) = element
                        && self.prune_pattern(pattern)
                    {
                        let removed = element.take().expect("checked above");
                        self.account().visit_binding_pattern(&removed);
                        self.changed = true;
                    }
                }
                if let Some(rest) = &mut array.rest
                    && self.prune_pattern(&mut rest.argument)
                {
                    array.rest = None;
                    self.changed = true;
                }
                // A removed element leaves a hole when later ones remain; trailing holes go.
                while matches!(array.elements.last(), Some(None)) {
                    array.elements.pop();
                }
                array.elements.is_empty() && array.rest.is_none()
            }
        }
    }

    /// Prunes removed declarators out of a declaration, wherever it sits. Returns whether none
    /// is left.
    fn prune_declaration(&mut self, declaration: &mut VariableDeclaration<'a>) -> bool {
        let mut index = 0;
        while index < declaration.declarations.len() {
            let declarator = &mut declaration.declarations[index];
            let remove = self.removes_declarator(declarator)
                || (!matches!(declarator.id, BindingPattern::BindingIdentifier(_))
                    && self.prune_pattern(&mut declarator.id));
            if remove {
                // The initializer goes with its declarator, so its references cascade.
                let removed = declaration.declarations.remove(index);
                self.account().visit_variable_declarator(&removed);
                self.changed = true;
            } else {
                index += 1;
            }
        }
        declaration.declarations.is_empty()
    }

    /// Whether `statement` was a declaration (possibly behind labels) that pruning emptied.
    fn statement_fully_removed(&mut self, statement: &mut Statement<'a>) -> bool {
        match statement {
            Statement::VariableDeclaration(declaration) => self.prune_declaration(declaration),
            // An emptied labeled declaration takes its labels with it.
            Statement::LabeledStatement(labeled) => self.statement_fully_removed(&mut labeled.body),
            _ => false,
        }
    }

    /// An emptied declaration as an `if` or loop body becomes `{}`.
    fn empty_removed_body(&mut self, body: &mut Statement<'a>) {
        if self.statement_fully_removed(body) {
            *body = Statement::new_block_statement(SPAN, ArenaVec::new_in(self.ast), self.ast);
            self.changed = true;
        }
    }

    /// Prunes an import's removed specifiers. Returns whether the declaration stays.
    fn prune_import(&mut self, import: &mut ImportDeclaration<'a>) -> bool {
        let Some(specifiers) = &mut import.specifiers else {
            return true;
        };
        let had = specifiers.len();
        let generated = self
            .removals
            .generated_import
            .then_some(self.state.generated.name);
        let removals = &self.removals;
        let removed = &mut self.state.removed;
        specifiers.retain(|specifier| {
            let (node, local) = match specifier {
                ImportDeclarationSpecifier::ImportSpecifier(it) => (it.node_id(), &it.local),
                ImportDeclarationSpecifier::ImportDefaultSpecifier(it) => (it.node_id(), &it.local),
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(it) => {
                    (it.node_id(), &it.local)
                }
            };
            // The generated import has no id of its own; it is the one spelled so.
            let remove = if node == NodeId::DUMMY {
                generated == Some(local.name.as_str())
            } else {
                removals.nodes.contains(&node)
            };
            if remove {
                removed.insert(node);
            }
            !remove
        });
        let pruned = specifiers.len() != had;
        if pruned {
            self.changed = true;
        }
        // A pruned import left with type-only specifiers would still emit a bare module edge to
        // the server module: it goes with its last value specifier (solid-start #2273).
        let type_only = import.import_kind.is_type()
            || specifiers.iter().all(|specifier| {
                matches!(specifier, ImportDeclarationSpecifier::ImportSpecifier(it)
                    if it.import_kind.is_type())
            });
        !(had > 0 && (specifiers.is_empty() || (pruned && type_only)))
    }
}

impl<'a: 'n, 'n> VisitMut<'a> for Remover<'_, 'n, '_, 'a> {
    fn visit_statements(&mut self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        let mut index = 0;
        while index < statements.len() {
            let keep =
                match &mut statements[index] {
                    Statement::ClassDeclaration(class)
                        if self.removals.nodes.contains(&class.node_id()) =>
                    {
                        self.account().visit_class(class);
                        false
                    }
                    statement @ (Statement::VariableDeclaration(_)
                    | Statement::LabeledStatement(_)) => !self.statement_fully_removed(statement),
                    Statement::ImportDeclaration(import) => self.prune_import(import),
                    _ => true,
                };
            if keep {
                index += 1;
            } else {
                statements.remove(index);
                self.changed = true;
            }
        }
        for statement in statements.iter_mut() {
            walk_mut::walk_statement(self, statement);
        }
    }

    /// An emptied `for` init drops (`for (;;)`).
    fn visit_for_statement(&mut self, it: &mut ForStatement<'a>) {
        if let Some(ForStatementInit::VariableDeclaration(declaration)) = &mut it.init
            && self.prune_declaration(declaration)
        {
            it.init = None;
            self.changed = true;
        }
        self.empty_removed_body(&mut it.body);
        walk_mut::walk_for_statement(self, it);
    }

    /// A loop's binding pattern prunes element by element, but stays (as `{}` or `[]`) for the
    /// iteration.
    fn visit_for_in_statement(&mut self, it: &mut ForInStatement<'a>) {
        self.prune_loop_left(&mut it.left);
        self.empty_removed_body(&mut it.body);
        walk_mut::walk_for_in_statement(self, it);
    }

    fn visit_for_of_statement(&mut self, it: &mut ForOfStatement<'a>) {
        self.prune_loop_left(&mut it.left);
        self.empty_removed_body(&mut it.body);
        walk_mut::walk_for_of_statement(self, it);
    }

    /// An emptied `if` arm becomes `{}`; an emptied `else` drops.
    fn visit_if_statement(&mut self, it: &mut IfStatement<'a>) {
        self.empty_removed_body(&mut it.consequent);
        if let Some(alternate) = &mut it.alternate
            && self.statement_fully_removed(alternate)
        {
            it.alternate = None;
            self.changed = true;
        }
        walk_mut::walk_if_statement(self, it);
    }

    fn visit_while_statement(&mut self, it: &mut WhileStatement<'a>) {
        self.empty_removed_body(&mut it.body);
        walk_mut::walk_while_statement(self, it);
    }

    fn visit_do_while_statement(&mut self, it: &mut DoWhileStatement<'a>) {
        self.empty_removed_body(&mut it.body);
        walk_mut::walk_do_while_statement(self, it);
    }
}

impl<'a: 'n, 'n> Remover<'_, 'n, '_, 'a> {
    fn prune_loop_left(&mut self, left: &mut ForStatementLeft<'a>) {
        if let ForStatementLeft::VariableDeclaration(declaration) = left {
            for declarator in declaration.declarations.iter_mut() {
                if !matches!(declarator.id, BindingPattern::BindingIdentifier(_)) {
                    self.prune_pattern(&mut declarator.id);
                }
            }
        }
    }
}
