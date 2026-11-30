//! The solid-refresh HMR pass (`jsx: false` mode, as `@solidjs/vite-plugin` runs it): registers
//! components with the refresh runtime so an edit hot-swaps them.
//!
//! The runtime ABI is frozen: `$$registry()`, `$$component(registry, name, component,
//! { location?, signature?, dependencies? })`, `$$refresh(bundler, hot, registry)` and
//! `$$decline(bundler, hot)`, imported from `importSource`.
//!
//! What to register, and every signature that can be known before the tree changes, comes from
//! the `refresh` fact. In order, the pass:
//!
//! 1. fixes render calls: `render(...)` becomes `const _cleanup = render(...);
//!    if (hot) hot.dispose(_cleanup);` (a block when it was a lone `if`/loop body);
//! 2. hoists component `function` declarations to the top of the module, in the order the Babel
//!    plugin's requeueing produces, leaving `export { F }` / `export default F` behind;
//! 3. wraps each registration in `$$component(...)`, declaring the registry right before the
//!    first one, and ends the module with `if (hot) { ...$$refresh(...) }`;
//! 4. prepends the runtime imports, the last one created first.
//!
//! A reloading module gets `if (hot) { ... }` declining updates instead, and render fixes only.

use oxc_allocator::{Box as ArenaBox, ReplaceWith, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_span::{GetSpan, SPAN, Span};
use oxc_str::{Ident, Str};
use oxc_syntax::node::NodeId;
use solid_kernel::location::line_column;
use solid_semantic::{
    Component, Needs, RefreshFacts, RefreshMode, RefreshOptions, Registration, Signature,
};
use solid_syntax::{Module, babel};

use solid_kernel::Names;

use crate::{Pass, PassCx, spelled_in};

/// The runtime modes `solid-js/refresh` knows: Vite's `import.meta.hot`, and the `module.hot` /
/// `import.meta.webpackHot` shape every other bundler exposes, which the runtime probes itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bundler {
    Vite,
    Standard,
}

impl Bundler {
    fn as_str(self) -> &'static str {
        match self {
            Bundler::Vite => "vite",
            Bundler::Standard => "standard",
        }
    }
}

pub struct Refresh {
    pub bundler: Bundler,
    /// Clean up top-level `render()`/`hydrate()` calls on dispose.
    pub fix_render: bool,
    /// Give components `signature` and `dependencies` metadata.
    pub granular: bool,
    /// The path `location` metadata starts with; no locations without one.
    pub location_base: Option<String>,
    pub import_source: String,
}

impl Refresh {
    /// What analysis has to find for this configuration.
    pub fn analysis(&self) -> RefreshOptions {
        RefreshOptions {
            render_fix: self.fix_render,
            signatures: self.granular,
        }
    }
}

impl Pass for Refresh {
    fn name(&self) -> &'static str {
        "refresh"
    }

    fn needs(&self) -> Needs {
        Needs::REFRESH
    }

    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>) {
        let facts = cx.facts.refresh();
        if facts.mode == RefreshMode::Skip {
            return;
        }
        // Refresh keeps JSX and names component dependencies, so a member tag that does not
        // start with a value (`<class.v>`) would print as code that does not parse.
        if let Some(error) = solid_plan::member_tag_error(module) {
            cx.diagnostics.push(error);
            return;
        }
        let source = module.source();
        // Legacy also avoids the labels `break` and `continue` name, declared or not.
        let jumps = jump_labels(&module.program);
        let Program { body, comments, .. } = &mut module.program;
        let spelled = spelled_in(&cx.facts.scoping);
        let taken = |name: &str| spelled(name) || jumps.iter().any(|label| label == name);
        let mut rewriter = Rewriter {
            config: self,
            facts,
            ast: &cx.ast,
            source,
            comments,
            names: Names::new(&taken),
            imports: Vec::new(),
            registry: None,
            changed: false,
            render_at_start: false,
        };
        rewriter.run(body);
        if rewriter.changed {
            cx.mark_changed();
        }
    }
}

struct Registry<'a> {
    name: Ident<'a>,
    refresh: Ident<'a>,
    /// Where the declaration goes, and the declaration, until the wrapping is done.
    declaration: Option<(usize, Statement<'a>)>,
}

struct Rewriter<'a, 'f> {
    config: &'f Refresh,
    facts: &'f RefreshFacts,
    ast: &'f AstBuilder<'a>,
    source: &'a str,
    comments: &'f [Comment],
    names: Names<'f>,
    /// (imported, local), in creation order.
    imports: Vec<(&'static str, Ident<'a>)>,
    registry: Option<Registry<'a>>,
    changed: bool,
    /// The module starts with a render call (see `fix_render_calls`).
    render_at_start: bool,
}

impl<'a> Rewriter<'a, '_> {
    fn run(&mut self, body: &mut ArenaVec<'a, Statement<'a>>) {
        if self.facts.mode == RefreshMode::Reload {
            let decline = self.decline_block();
            body.push(decline);
            self.changed = true;
            self.fix_render_calls(body);
            self.prepend_imports(body);
            return;
        }
        self.fix_render_calls(body);
        if !self.facts.registrations.is_empty() {
            self.hoist_functions(body);
            self.wrap(body);
        }
        if let Some(registry) = &mut self.registry {
            let (index, declaration) = registry.declaration.take().expect("declared once");
            body.insert(index, declaration);
            let block = self.refresh_block();
            body.push(block);
        }
        self.prepend_imports(body);
    }

    fn ident(&self, name: &str) -> Ident<'a> {
        Ident::from_str_in(name, self.ast)
    }

    fn fresh(&mut self, base: &str) -> Ident<'a> {
        // `_base`, `_base2`, ...
        let name = self.names.fresh(&format!("_{base}"));
        self.ident(&name)
    }

    /// Babel's `getImportIdentifier`: one local per helper.
    fn import(&mut self, imported: &'static str) -> Ident<'a> {
        if let Some((_, local)) = self.imports.iter().find(|(name, _)| *name == imported) {
            return *local;
        }
        let local = self.fresh(imported);
        self.imports.push((imported, local));
        local
    }

    /// Babel unshifts each import as it is created, so the last one created comes first.
    fn prepend_imports(&mut self, body: &mut ArenaVec<'a, Statement<'a>>) {
        if self.imports.is_empty() {
            return;
        }
        let ast = self.ast;
        let source = Str::from_str_in(&self.config.import_source, ast);
        let mut statements = ArenaVec::with_capacity_in(self.imports.len() + body.len(), ast);
        for &(imported, local) in self.imports.iter().rev() {
            let specifier = ImportDeclarationSpecifier::new_import_specifier(
                SPAN,
                ModuleExportName::new_identifier_name(SPAN, imported, ast),
                BindingIdentifier::new(SPAN, local, ast),
                ImportOrExportKind::Value,
                ast,
            );
            statements.push(Statement::ImportDeclaration(ImportDeclaration::boxed(
                SPAN,
                Some(ArenaVec::from_value_in(specifier, ast)),
                StringLiteral::new(SPAN, source, None, ast),
                None,
                None,
                ImportOrExportKind::Value,
                ast,
            )));
        }
        statements.extend(body.drain(..));
        *body = statements;
    }

    // --- Render calls -------------------------------------------------------------------------

    fn fix_render_calls(&mut self, body: &mut ArenaVec<'a, Statement<'a>>) {
        if self.config.fix_render && !self.facts.render_calls.is_empty() {
            // Legacy finds render calls by where they start: a generated statement (spanned at
            // 0) matches one that starts the module.
            self.render_at_start = body
                .first()
                .is_some_and(|first| first.span().start == 0 && self.is_render_call(first));
            self.fix_statements(body);
        }
    }

    fn is_render_call(&self, statement: &Statement<'a>) -> bool {
        matches!(statement, Statement::ExpressionStatement(statement)
            if self.facts.render_calls.contains(&statement.node_id())
                || (self.render_at_start
                    && statement.node_id() == NodeId::DUMMY
                    && statement.span.start == 0))
    }

    fn fix_statements(&mut self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        let mut index = 0;
        while index < statements.len() {
            if self.is_render_call(&statements[index]) {
                let dispose = self.fix_render_call(&mut statements[index]);
                statements.insert(index + 1, dispose);
                index += 2;
            } else {
                self.fix_children(&mut statements[index]);
                index += 1;
            }
        }
    }

    /// A lone `if`/loop body: the fixed call and its cleanup become a block, as Babel's
    /// `insertAfter` does.
    fn fix_slot(&mut self, slot: &mut Statement<'a>) {
        if self.is_render_call(slot) {
            let dispose = self.fix_render_call(slot);
            let ast = self.ast;
            slot.replace_with(|cleanup| {
                Statement::new_block_statement(
                    SPAN,
                    ArenaVec::from_array_in([cleanup, dispose], ast),
                    ast,
                )
            });
        } else {
            self.fix_children(slot);
        }
    }

    fn fix_children(&mut self, statement: &mut Statement<'a>) {
        match statement {
            Statement::BlockStatement(block) => self.fix_statements(&mut block.body),
            Statement::IfStatement(statement) => {
                self.fix_slot(&mut statement.consequent);
                if let Some(alternate) = &mut statement.alternate {
                    self.fix_slot(alternate);
                }
            }
            Statement::ForStatement(statement) => self.fix_slot(&mut statement.body),
            Statement::ForInStatement(statement) => self.fix_slot(&mut statement.body),
            Statement::ForOfStatement(statement) => self.fix_slot(&mut statement.body),
            Statement::WhileStatement(statement) => self.fix_slot(&mut statement.body),
            Statement::DoWhileStatement(statement) => self.fix_slot(&mut statement.body),
            Statement::LabeledStatement(statement) => self.fix_slot(&mut statement.body),
            Statement::TryStatement(statement) => {
                self.fix_statements(&mut statement.block.body);
                if let Some(handler) = &mut statement.handler {
                    self.fix_statements(&mut handler.body.body);
                }
                if let Some(finalizer) = &mut statement.finalizer {
                    self.fix_statements(&mut finalizer.body);
                }
            }
            Statement::SwitchStatement(statement) => {
                for case in &mut statement.cases {
                    self.fix_statements(&mut case.consequent);
                }
            }
            Statement::FunctionDeclaration(function) => self.fix_function(function),
            Statement::ExportDeclaration(export) => {
                if let Declaration::FunctionDeclaration(function) = &mut export.declaration {
                    self.fix_function(function);
                }
            }
            Statement::ExportDefaultDeclaration(export) => {
                if let ExportDefaultDeclarationKind::FunctionDeclaration(function) =
                    &mut export.declaration
                {
                    self.fix_function(function);
                }
            }
            _ => {}
        }
    }

    fn fix_function(&mut self, function: &mut Function<'a>) {
        if let Some(body) = &mut function.body {
            self.fix_statements(&mut body.statements);
        }
    }

    /// Turns the render call statement into `const _cleanup = <call>;` and returns
    /// `if (<hot>) <hot>.dispose(_cleanup);`.
    fn fix_render_call(&mut self, statement: &mut Statement<'a>) -> Statement<'a> {
        let name = self.fresh("cleanup");
        let ast = self.ast;
        statement.replace_with(|statement| {
            let Statement::ExpressionStatement(statement) = statement else {
                unreachable!("checked by is_render_call");
            };
            let ExpressionStatement {
                span, expression, ..
            } = statement.unbox();
            const_statement(span, name, expression, ast)
        });
        let dispose = self.hot_call("dispose", [Argument::new_identifier(SPAN, name, ast)]);
        self.changed = true;
        Statement::new_if_statement(
            SPAN,
            self.hot(),
            Statement::new_expression_statement(SPAN, dispose, ast),
            None,
            ast,
        )
    }

    // --- Hoisting -----------------------------------------------------------------------------

    fn is_hoisted(&self, function: &Function<'a>) -> bool {
        matches!(
            self.facts.registrations.get(&function.node_id()),
            Some(Registration::Function(_))
        )
    }

    /// Component `function` declarations move to the top, in reverse order, except that when
    /// the first one was exported it ends up first (the Babel plugin requeues exactly that
    /// one). An export leaves `export { F }` or `export default F` in its place.
    fn hoist_functions(&mut self, body: &mut ArenaVec<'a, Statement<'a>>) {
        let ast = self.ast;
        let mut hoisted = Vec::new();
        let mut rest = ArenaVec::with_capacity_in(body.len(), ast);
        let mut first_exported = None;
        for statement in body.drain(..) {
            match statement {
                Statement::FunctionDeclaration(function) if self.is_hoisted(&function) => {
                    hoisted.push(Statement::FunctionDeclaration(function));
                    first_exported.get_or_insert(false);
                }
                Statement::ExportDeclaration(export)
                    if matches!(&export.declaration,
                        Declaration::FunctionDeclaration(function) if self.is_hoisted(function)) =>
                {
                    let Declaration::FunctionDeclaration(function) = export.unbox().declaration
                    else {
                        unreachable!("matched above");
                    };
                    let name = function_name(&function);
                    hoisted.push(Statement::FunctionDeclaration(function));
                    let specifier = ExportSpecifier::new(
                        SPAN,
                        ModuleExportName::new_identifier_reference(SPAN, name, ast),
                        ModuleExportName::new_identifier_name(SPAN, name, ast),
                        ImportOrExportKind::Value,
                        ast,
                    );
                    rest.push(Statement::ExportNamedDeclaration(
                        ExportNamedDeclaration::boxed(
                            SPAN,
                            ArenaVec::from_value_in(specifier, ast),
                            ImportOrExportKind::Value,
                            ast,
                        ),
                    ));
                    first_exported.get_or_insert(true);
                }
                Statement::ExportDefaultDeclaration(export)
                    if matches!(&export.declaration,
                        ExportDefaultDeclarationKind::FunctionDeclaration(function)
                            if self.is_hoisted(function)) =>
                {
                    let ExportDefaultDeclarationKind::FunctionDeclaration(function) =
                        export.unbox().declaration
                    else {
                        unreachable!("matched above");
                    };
                    let name = function_name(&function);
                    hoisted.push(Statement::FunctionDeclaration(function));
                    rest.push(Statement::ExportDefaultDeclaration(
                        ExportDefaultDeclaration::boxed(
                            SPAN,
                            ExportDefaultDeclarationKind::new_identifier(SPAN, name, ast),
                            ast,
                        ),
                    ));
                    first_exported.get_or_insert(true);
                }
                other => rest.push(other),
            }
        }
        hoisted.reverse();
        if first_exported == Some(true) {
            hoisted.rotate_right(1);
        }
        body.extend(hoisted);
        body.extend(rest);
    }

    // --- Wrapping -----------------------------------------------------------------------------

    fn wrap(&mut self, body: &mut ArenaVec<'a, Statement<'a>>) {
        let facts = self.facts;
        for index in 0..body.len() {
            match &mut body[index] {
                Statement::FunctionDeclaration(function) => {
                    if let Some(Registration::Function(component)) =
                        facts.registrations.get(&function.node_id())
                    {
                        body[index].replace_with(|statement| {
                            let Statement::FunctionDeclaration(function) = statement else {
                                unreachable!("matched above");
                            };
                            self.wrap_function(index, function, component)
                        });
                    }
                }
                Statement::VariableDeclaration(declaration) => {
                    self.wrap_declarators(index, declaration);
                }
                Statement::ExportDeclaration(export) => {
                    if let Declaration::VariableDeclaration(declaration) = &mut export.declaration {
                        self.wrap_declarators(index, declaration);
                    }
                }
                _ => {}
            }
        }
    }

    fn wrap_declarators(&mut self, index: usize, declaration: &mut VariableDeclaration<'a>) {
        let facts = self.facts;
        for declarator in &mut declaration.declarations {
            let Some(registration) = facts.registrations.get(&declarator.node_id()) else {
                continue;
            };
            let BindingPattern::BindingIdentifier(id) = &declarator.id else {
                continue;
            };
            let name = id.name;
            let init = unwrap_expression(declarator.init.take().expect("registered with an init"));
            let wrapped = match registration {
                Registration::Declarator(component) => {
                    let signature = component.signature.map(|signature| match signature {
                        Signature::Hash(hash) => hash,
                        Signature::AfterRenderFix => {
                            unreachable!("only function declarations hold render calls")
                        }
                    });
                    self.wrap_component(index, name, init, component, signature)
                }
                Registration::Context => {
                    let arguments = self.registration_arguments(index, name, init);
                    self.component_call(arguments)
                }
                Registration::Function(_) => unreachable!("functions are keyed by their function"),
            };
            declarator.init = Some(wrapped);
        }
    }

    /// `function F() {}` becomes `const F = $$component(..., function F() {}, {...})`. As in
    /// Babel's `t.functionExpression(id, params, body)`, the TypeScript parts are dropped.
    fn wrap_function(
        &mut self,
        index: usize,
        mut function: ArenaBox<'a, Function<'a>>,
        component: &Component,
    ) -> Statement<'a> {
        let span = function.span;
        let name = function_name(&function);
        let signature = component.signature.map(|signature| match signature {
            Signature::Hash(hash) => hash,
            Signature::AfterRenderFix => {
                let printed =
                    babel::print_function_as_expression(self.source, self.comments, &function);
                solid_kernel::hash::xxhash32(printed.as_bytes(), 0)
            }
        });
        function.r#type = FunctionType::FunctionExpression;
        function.type_parameters = None;
        function.return_type = None;
        function.this_param = None;
        function.declare = false;
        let wrapped = self.wrap_component(
            index,
            name,
            Expression::FunctionExpression(function),
            component,
            signature,
        );
        const_statement(span, name, wrapped, self.ast)
    }

    /// `$$component(_REGISTRY, "Name", component, { location, signature, dependencies })`.
    fn wrap_component(
        &mut self,
        index: usize,
        name: Ident<'a>,
        init: Expression<'a>,
        component: &Component,
        signature: Option<u32>,
    ) -> Expression<'a> {
        let mut arguments = self.registration_arguments(index, name, init);
        let ast = self.ast;
        let mut properties = ArenaVec::new_in(ast);
        if let Some(base) = &self.config.location_base {
            let (line, column) = line_column(self.source, component.start);
            let location = Str::from_str_in(&format!("{base}:{line}:{column}"), ast);
            properties.push(property(
                "location",
                Expression::new_string_literal(SPAN, location, None, ast),
                ast,
            ));
        }
        if let Some(signature) = signature {
            let signature = Str::from_str_in(&format!("{signature:x}"), ast);
            properties.push(property(
                "signature",
                Expression::new_string_literal(SPAN, signature, None, ast),
                ast,
            ));
            if !component.dependencies.is_empty() {
                properties.push(property(
                    "dependencies",
                    self.dependencies(&component.dependencies),
                    ast,
                ));
            }
        }
        arguments.push(Argument::new_object_expression(SPAN, properties, ast));
        self.component_call(arguments)
    }

    /// `() => ({ a, b })`.
    fn dependencies(&self, names: &[String]) -> Expression<'a> {
        let ast = self.ast;
        let properties = ArenaVec::from_iter_in(
            names.iter().map(|name| {
                let name = self.ident(name);
                ObjectPropertyKind::new_object_property(
                    SPAN,
                    PropertyKind::Init,
                    PropertyKey::new_static_identifier(SPAN, name, ast),
                    Expression::new_identifier(SPAN, name, ast),
                    false,
                    true,
                    ast,
                )
            }),
            ast,
        );
        arrow(
            Expression::new_object_expression(SPAN, properties, ast),
            ast,
        )
    }

    /// `_REGISTRY, "Name", init`, declaring the registry on first use.
    fn registration_arguments(
        &mut self,
        index: usize,
        name: Ident<'a>,
        init: Expression<'a>,
    ) -> ArenaVec<'a, Argument<'a>> {
        let registry = self.registry(index);
        let ast = self.ast;
        let mut arguments = ArenaVec::with_capacity_in(4, ast);
        arguments.push(Argument::new_identifier(SPAN, registry, ast));
        arguments.push(Argument::new_string_literal(SPAN, name, None, ast));
        arguments.push(Argument::from(init));
        arguments
    }

    fn component_call(&mut self, arguments: ArenaVec<'a, Argument<'a>>) -> Expression<'a> {
        let callee = self.import("$$component");
        self.changed = true;
        let ast = self.ast;
        Expression::new_call_expression(
            SPAN,
            Expression::new_identifier(SPAN, callee, ast),
            None,
            arguments,
            false,
            ast,
        )
    }

    /// The registry's name; on first use, `const _REGISTRY = _$$registry();`, to be declared at
    /// `index`.
    fn registry(&mut self, index: usize) -> Ident<'a> {
        if let Some(registry) = &self.registry {
            return registry.name;
        }
        let create = self.import("$$registry");
        let name = self.fresh("REGISTRY");
        let ast = self.ast;
        let call = Expression::new_call_expression(
            SPAN,
            Expression::new_identifier(SPAN, create, ast),
            None,
            ArenaVec::new_in(ast),
            false,
            ast,
        );
        let declaration = const_statement(SPAN, name, call, ast);
        let refresh = self.import("$$refresh");
        self.registry = Some(Registry {
            name,
            refresh,
            declaration: Some((index, declaration)),
        });
        name
    }

    // --- Hot blocks ---------------------------------------------------------------------------

    /// `import.meta.hot` or `module.hot`.
    fn hot(&self) -> Expression<'a> {
        let ast = self.ast;
        let object = match self.config.bundler {
            Bundler::Vite => Expression::new_import_meta(SPAN, ast),
            Bundler::Standard => Expression::new_identifier(SPAN, "module", ast),
        };
        Expression::new_static_member_expression(
            SPAN,
            object,
            IdentifierName::new(SPAN, "hot", ast),
            false,
            ast,
        )
    }

    /// `<hot>.<method>(arguments)`.
    fn hot_call<const N: usize>(
        &self,
        method: &'static str,
        arguments: [Argument<'a>; N],
    ) -> Expression<'a> {
        let ast = self.ast;
        let callee = Expression::new_static_member_expression(
            SPAN,
            self.hot(),
            IdentifierName::new(SPAN, method, ast),
            false,
            ast,
        );
        Expression::new_call_expression(
            SPAN,
            callee,
            None,
            ArenaVec::from_array_in(arguments, ast),
            false,
            ast,
        )
    }

    /// `if (<hot>) { ... }`.
    fn hot_block(&self, statements: ArenaVec<'a, Statement<'a>>) -> Statement<'a> {
        let ast = self.ast;
        Statement::new_if_statement(
            SPAN,
            self.hot(),
            Statement::new_block_statement(SPAN, statements, ast),
            None,
            ast,
        )
    }

    /// `"<bundler>", <hot>` for the runtime's `$$refresh` and `$$decline`.
    fn runtime_call<const N: usize>(
        &self,
        callee: Ident<'a>,
        extra: [Argument<'a>; N],
    ) -> Statement<'a> {
        let ast = self.ast;
        let mut arguments = ArenaVec::with_capacity_in(2 + N, ast);
        arguments.push(Argument::new_string_literal(
            SPAN,
            self.config.bundler.as_str(),
            None,
            ast,
        ));
        arguments.push(Argument::from(self.hot()));
        arguments.extend(extra);
        let call = Expression::new_call_expression(
            SPAN,
            Expression::new_identifier(SPAN, callee, ast),
            None,
            arguments,
            false,
            ast,
        );
        Statement::new_expression_statement(SPAN, call, ast)
    }

    /// `if (<hot>) { [<hot>.accept();] _$$refresh("<bundler>", <hot>, _REGISTRY); }`.
    fn refresh_block(&self) -> Statement<'a> {
        let ast = self.ast;
        let registry = self
            .registry
            .as_ref()
            .expect("a registration declared the registry");
        let mut statements = ArenaVec::with_capacity_in(2, ast);
        if self.config.bundler == Bundler::Vite {
            statements.push(Statement::new_expression_statement(
                SPAN,
                self.hot_call("accept", []),
                ast,
            ));
        }
        statements.push(self.runtime_call(
            registry.refresh,
            [Argument::new_identifier(SPAN, registry.name, ast)],
        ));
        self.hot_block(statements)
    }

    /// Vite: `if (<hot>) { <hot>.accept(() => <hot>.invalidate()); }`; otherwise
    /// `if (<hot>) { _$$decline("<bundler>", <hot>); }`.
    fn decline_block(&mut self) -> Statement<'a> {
        let ast = self.ast;
        let statement = if self.config.bundler == Bundler::Vite {
            let invalidate = arrow(self.hot_call("invalidate", []), ast);
            Statement::new_expression_statement(
                SPAN,
                self.hot_call("accept", [Argument::from(invalidate)]),
                ast,
            )
        } else {
            let decline = self.import("$$decline");
            self.runtime_call(decline, [])
        };
        self.hot_block(ArenaVec::from_value_in(statement, ast))
    }
}

/// The labels `break` and `continue` statements name.
fn jump_labels(program: &Program<'_>) -> Vec<String> {
    struct Jumps(Vec<String>);
    impl<'a> oxc_ast_visit::Visit<'a> for Jumps {
        fn visit_break_statement(&mut self, statement: &BreakStatement<'a>) {
            self.0
                .extend(statement.label.as_ref().map(|label| label.name.to_string()));
        }
        fn visit_continue_statement(&mut self, statement: &ContinueStatement<'a>) {
            self.0
                .extend(statement.label.as_ref().map(|label| label.name.to_string()));
        }
    }
    let mut jumps = Jumps(Vec::new());
    oxc_ast_visit::Visit::visit_program(&mut jumps, program);
    jumps.0
}

fn function_name<'a>(function: &Function<'a>) -> Ident<'a> {
    function
        .id
        .as_ref()
        .expect("component functions are named")
        .name
}

/// `const <name> = <init>;`, every node spanning `span`.
fn const_statement<'a>(
    span: Span,
    name: Ident<'a>,
    init: Expression<'a>,
    ast: &AstBuilder<'a>,
) -> Statement<'a> {
    let declarator = VariableDeclarator::new(
        span,
        BindingPattern::new_binding_identifier(span, name, ast),
        None,
        Some(init),
        false,
        ast,
    );
    Statement::VariableDeclaration(VariableDeclaration::boxed(
        span,
        VariableDeclarationKind::Const,
        ArenaVec::from_value_in(declarator, ast),
        false,
        ast,
    ))
}

/// `key: value`.
fn property<'a>(
    key: &'static str,
    value: Expression<'a>,
    ast: &AstBuilder<'a>,
) -> ObjectPropertyKind<'a> {
    ObjectPropertyKind::new_object_property(
        SPAN,
        PropertyKind::Init,
        PropertyKey::new_static_identifier(SPAN, key, ast),
        value,
        false,
        false,
        ast,
    )
}

/// `() => <body>`.
fn arrow<'a>(body: Expression<'a>, ast: &AstBuilder<'a>) -> Expression<'a> {
    let params = FormalParameters::boxed(
        SPAN,
        FormalParameterKind::ArrowFormalParameters,
        ArenaVec::new_in(ast),
        None,
        ast,
    );
    Expression::new_arrow_function_expression(
        SPAN,
        false,
        None,
        params,
        None,
        ArrowFunctionBody::from(body),
        ast,
    )
}

/// The init without its TypeScript wrappers, which the wrapped output drops.
fn unwrap_expression(expression: Expression<'_>) -> Expression<'_> {
    match expression {
        Expression::TSAsExpression(inner) => unwrap_expression(inner.unbox().expression),
        Expression::TSSatisfiesExpression(inner) => unwrap_expression(inner.unbox().expression),
        Expression::TSNonNullExpression(inner) => unwrap_expression(inner.unbox().expression),
        Expression::TSTypeAssertion(inner) => unwrap_expression(inner.unbox().expression),
        Expression::TSInstantiationExpression(inner) => unwrap_expression(inner.unbox().expression),
        Expression::ParenthesizedExpression(inner) => unwrap_expression(inner.unbox().expression),
        other => other,
    }
}
