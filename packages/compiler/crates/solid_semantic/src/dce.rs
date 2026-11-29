//! What dead-code removal may remove after the client build replaces server functions.
//!
//! The client build replaces each extracted function with a reference, so whatever only those
//! bodies used must go: that is the guarantee server code does not reach the browser. Removal
//! starts from the names the replaced bodies referenced ("orphans"), and spreads to the names
//! each removed declaration referenced. Bindings that were unreferenced before the transform
//! are not orphans and stay.
//!
//! The counts here describe the tree as the server-function pass leaves it, not the original:
//! the replaced bodies are gone, and so are the type parameters and return types of bubbled
//! function declarations, and a bubbled `const f = function f() {}` reads `f` inside its own
//! body as the function expression's name, not the `const`.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_syntax::{node::NodeId, reference::ReferenceId, scope::ScopeFlags, symbol::SymbolId};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::server::{ServerFacts, bubbled};

pub struct DceFacts {
    /// Names the replaced functions referenced: the bindings removal starts from.
    pub orphans: FxHashSet<String>,
    /// Read references to each symbol (by index) in the transformed tree.
    pub reads: Vec<u32>,
    /// How each removable declaration goes, keyed by the node `Scoping` records as declaring
    /// a symbol. A declaring node that is not here (a parameter, a catch binding) stays.
    pub declarations: FxHashMap<NodeId, Removal>,
    /// Names the module exports; a top-level binding with one of them stays.
    pub exported: FxHashSet<String>,
    /// References inside a bubbled function to its own name: once bubbled they read the
    /// function expression's name, so removing them reads nothing less from the `const`.
    pub self_references: FxHashSet<ReferenceId>,
    /// A direct `eval` outside the replaced functions can read any binding: nothing is removed.
    pub direct_eval: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// `const x = ...`: the declarator goes.
    Declarator,
    /// A name in a destructuring pattern, a loop's included: the pattern element goes.
    Pattern,
    /// `for (const x of xs)`: the loop needs its binding.
    LoopBinding,
    /// An import specifier goes, and its declaration with its last value specifier.
    Import,
    /// A function declaration, bubbled into `const f = function f() {}` (or `const f =
    /// <reference>` once extracted): that declarator, which binds the same symbol, goes.
    Function,
    /// A class declaration statement goes.
    Class,
}

pub(crate) fn analyze(program: &Program<'_>, scoping: &Scoping, server: &ServerFacts) -> DceFacts {
    let mut walker = Walker {
        scoping,
        sites: server.sites.iter().map(|site| site.function).collect(),
        in_site: false,
        erased: false,
        own_names: Vec::new(),
        facts: DceFacts {
            orphans: FxHashSet::default(),
            reads: vec![0; scoping.symbols_len()],
            declarations: FxHashMap::default(),
            exported: exported_names(program),
            self_references: FxHashSet::default(),
            direct_eval: false,
        },
    };
    walker.visit_program(program);
    walker.facts
}

/// Exported names as the bubbled module spells them: `export function f` became `export { f }`
/// and `export default function f` became `export default f`.
fn exported_names(program: &Program<'_>) -> FxHashSet<String> {
    let mut names = FxHashSet::default();
    for statement in &program.body {
        match statement {
            Statement::ExportNamedDeclaration(export) => {
                for specifier in &export.specifiers {
                    if let Some(local) = specifier.local.identifier_name() {
                        names.insert(local.to_string());
                    }
                }
            }
            Statement::ExportDeclaration(export) => match &export.declaration {
                Declaration::VariableDeclaration(declaration) => {
                    for declarator in &declaration.declarations {
                        for id in declarator.id.get_binding_identifiers() {
                            names.insert(id.name.to_string());
                        }
                    }
                }
                Declaration::FunctionDeclaration(function) => {
                    names.extend(function.id.as_ref().map(|id| id.name.to_string()));
                }
                Declaration::ClassDeclaration(class) => {
                    names.extend(class.id.as_ref().map(|id| id.name.to_string()));
                }
                _ => {}
            },
            Statement::ExportDefaultDeclaration(export) => match &export.declaration {
                ExportDefaultDeclarationKind::Identifier(identifier) => {
                    names.insert(identifier.name.to_string());
                }
                ExportDefaultDeclarationKind::FunctionDeclaration(function) => {
                    names.extend(function.id.as_ref().map(|id| id.name.to_string()));
                }
                _ => {}
            },
            _ => {}
        }
    }
    names
}

struct Walker<'s> {
    scoping: &'s Scoping,
    sites: FxHashSet<NodeId>,
    /// Inside a replaced function: gone from the transformed tree.
    in_site: bool,
    /// Inside the type parameters or return type of a bubbled declaration: gone too.
    erased: bool,
    /// The symbols of the bubbled declarations being walked.
    own_names: Vec<SymbolId>,
    facts: DceFacts,
}

impl Walker<'_> {
    fn declare(&mut self, node: NodeId, removal: Removal) {
        if !self.in_site {
            self.facts.declarations.insert(node, removal);
        }
    }

    /// Walks a bubbled function: what bubbling clears is erased, and its own name refers to
    /// the function expression inside it.
    fn visit_bubbled(&mut self, function: &Function<'_>) {
        let site = self.sites.contains(&function.node_id());
        // The `const` stays even when its function is extracted (the reference is its value).
        self.declare(function.node_id(), Removal::Function);
        let was_in_site = self.in_site;
        self.in_site |= site;
        let own = function.id.as_ref().and_then(|id| id.symbol_id.get());
        self.own_names.extend(own);
        if let Some(id) = &function.id {
            self.visit_binding_identifier(id);
        }
        let was_erased = std::mem::replace(&mut self.erased, true);
        if let Some(parameters) = &function.type_parameters {
            self.visit_ts_type_parameter_declaration(parameters);
        }
        if let Some(return_type) = &function.return_type {
            self.visit_ts_type_annotation(return_type);
        }
        self.erased = was_erased;
        if let Some(this) = &function.this_param {
            self.visit_ts_this_parameter(this);
        }
        self.visit_formal_parameters(&function.params);
        if let Some(body) = &function.body {
            self.visit_function_body(body);
        }
        if own.is_some() {
            self.own_names.pop();
        }
        self.in_site = was_in_site;
    }

    fn walk_site(&mut self, walk: impl FnOnce(&mut Self)) {
        let was_in_site = std::mem::replace(&mut self.in_site, true);
        walk(self);
        self.in_site = was_in_site;
    }
}

impl<'a> Visit<'a> for Walker<'_> {
    fn visit_statements(&mut self, statements: &oxc_allocator::Vec<'a, Statement<'a>>) {
        for statement in statements {
            match bubbled(statement) {
                Some(function) => self.visit_bubbled(function),
                None => self.visit_statement(statement),
            }
        }
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if self.in_site && !self.erased {
            self.facts.orphans.insert(it.name.to_string());
        }
        let Some(reference_id) = it.reference_id.get() else {
            return;
        };
        let reference = self.scoping.get_reference(reference_id);
        let Some(symbol) = reference.symbol_id() else {
            return;
        };
        if self.own_names.contains(&symbol) {
            self.facts.self_references.insert(reference_id);
            return;
        }
        if !self.in_site && !self.erased && reference.is_read() {
            self.facts.reads[symbol.index()] += 1;
        }
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        let function = match expression {
            Expression::ArrowFunctionExpression(arrow) => Some(arrow.node_id()),
            Expression::FunctionExpression(function) => Some(function.node_id()),
            _ => None,
        };
        if function.is_some_and(|id| self.sites.contains(&id)) {
            self.walk_site(|walker| walk::walk_expression(walker, expression));
        } else {
            walk::walk_expression(self, expression);
        }
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if !self.in_site
            && let Expression::Identifier(callee) = &call.callee
            && callee.name == "eval"
            && !callee.reference_id.get().is_some_and(|reference| {
                self.scoping.get_reference(reference).symbol_id().is_some()
            })
        {
            self.facts.direct_eval = true;
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        let removal = match declarator.id {
            BindingPattern::BindingIdentifier(_) => Removal::Declarator,
            _ => Removal::Pattern,
        };
        self.declare(declarator.node_id(), removal);
        walk::walk_variable_declarator(self, declarator);
    }

    fn visit_for_in_statement(&mut self, it: &ForInStatement<'a>) {
        walk::walk_for_in_statement(self, it);
        mark_loop_binding(self, &it.left);
    }

    fn visit_for_of_statement(&mut self, it: &ForOfStatement<'a>) {
        walk::walk_for_of_statement(self, it);
        mark_loop_binding(self, &it.left);
    }

    fn visit_import_specifier(&mut self, it: &ImportSpecifier<'a>) {
        self.declare(it.node_id(), Removal::Import);
    }

    fn visit_import_default_specifier(&mut self, it: &ImportDefaultSpecifier<'a>) {
        self.declare(it.node_id(), Removal::Import);
    }

    fn visit_import_namespace_specifier(&mut self, it: &ImportNamespaceSpecifier<'a>) {
        self.declare(it.node_id(), Removal::Import);
    }

    fn visit_class(&mut self, class: &Class<'a>) {
        if class.is_declaration() {
            self.declare(class.node_id(), Removal::Class);
        }
        walk::walk_class(self, class);
    }

    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        if self.sites.contains(&function.node_id()) {
            self.walk_site(|walker| walk::walk_function(walker, function, flags));
        } else {
            walk::walk_function(self, function, flags);
        }
    }
}

/// A loop's single binding cannot go: the iteration needs it.
fn mark_loop_binding(walker: &mut Walker<'_>, left: &ForStatementLeft<'_>) {
    if let ForStatementLeft::VariableDeclaration(declaration) = left {
        for declarator in &declaration.declarations {
            if matches!(declarator.id, BindingPattern::BindingIdentifier(_)) {
                walker.declare(declarator.node_id(), Removal::LoopBinding);
            }
        }
    }
}
