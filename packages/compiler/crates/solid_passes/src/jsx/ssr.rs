//! The JSX pass for SSR output: lays out every root with the [`SsrEmitter`], then builds and
//! splices each at its site, declares the temps of the roots lowered in expressions where
//! Babel's `Scope.push` puts them, and prepends the helper imports and template declarations.
//!
//! The SSR transform's walk also changes code around the roots, which the splicer repeats: a
//! class property arrow's expression body becomes a block (`() => { return value; }`), JSX or
//! not, and a scope that declares temps gets one `var` at its top.

use oxc_allocator::{TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::GetSpan;
use oxc_syntax::node::NodeId;
use oxc_syntax::scope::ScopeFlags;
use rustc_hash::FxHashMap;
use solid_emit_ssr::{
    Builder, Built, Layout, Refusal, SsrEmitter, SsrOptions, build_node, build_prelude, const_this,
    iife,
};
use solid_kernel::{Imports, Names};
use solid_plan::{CapturePlacement, Plans, RootKey};
use solid_syntax::Module;

use crate::PassCx;

pub(super) fn run<'a>(options: &SsrOptions<'_>, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>) {
    let plans = cx.plans.expect("the jsx pass reads the plans");
    let emitter = SsrEmitter::new(options);
    let taken = cx.facts.taken_names();
    let is_taken = |name: &str| taken.contains(name);
    let mut names = Names::new(&is_taken);
    let mut imports = Imports::default();
    let source = module.source();
    let layout = match emitter.layout(&module.program, plans, &mut names, &mut imports, source) {
        Ok(layout) => layout,
        Err(Refusal::Unsupported(unsupported)) => {
            cx.unsupported = Some(unsupported);
            return;
        }
        Err(Refusal::Error(error)) => {
            cx.diagnostics.push(error);
            return;
        }
    };

    let memo = options.memo_wrapper.map(|memo| format!("_${memo}"));
    let mut wont_escape = rustc_hash::FxHashSet::default();
    // The lowered `<Show>` elements whose children are a root of their own, and the callback
    // bodies that are, by span.
    let mut shows = rustc_hash::FxHashSet::default();
    let mut callback_bodies = FxHashMap::default();
    for (key, root) in &plans.roots {
        match key {
            RootKey::ShowBody { show } => {
                shows.insert(*show);
            }
            RootKey::ShowCallbackBody { .. } => {
                callback_bodies.insert((root.span.start, root.span.end), *key);
            }
            RootKey::Jsx(_) => {}
        }
    }
    let mut splicer = Splicer {
        builder: Builder {
            ast: &cx.ast,
            imports: &mut imports,
            module_name: options.module_name,
            memo: memo.as_deref(),
            wont_escape: &mut wont_escape,
            shows: &shows,
            this_names: &layout.this_names,
        },
        plans,
        layout: &layout,
        frames: Vec::new(),
        program_vars: Vec::new(),
        callees: Vec::new(),
        built_shows: rustc_hash::FxHashSet::default(),
        callback_bodies: &callback_bodies,
        captures: Captures::of(&layout),
        spliced: 0,
    };
    splicer.visit_program(&mut module.program);
    debug_assert_eq!(splicer.spliced, plans.roots.len(), "every root is spliced");

    let program_vars = splicer.program_vars();
    let prelude = build_prelude(&cx.ast, &imports, &layout, &program_vars);
    if !prelude.is_empty() {
        let body = &mut module.program.body;
        let mut statements = ArenaVec::with_capacity_in(prelude.len() + body.len(), &cx.ast);
        statements.extend(prelude);
        statements.extend(body.drain(..));
        *body = statements;
    }
    cx.mark_changed();
}

/// The scopes Babel's `Scope.push` tells apart when it declares a temp.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// A function's or block-bodied arrow's body.
    FunctionBody,
    /// An expression-bodied arrow: its body becomes a block, unless the arrow is called in place
    /// and takes the temps as parameters.
    ArrowExpression,
    /// A block statement, a loop (its body becomes a block) or a class static block.
    Block,
    /// A switch statement: its temps go to the enclosing function.
    Switch,
    /// A function's parameters: their temps go outside the function.
    Params,
    /// A class property arrow's expression body, which becomes a block anyway.
    Field,
}

/// A scope being walked, and the temps it declares, each with when its root was lowered (the
/// order legacy pushed them in).
struct Frame<'a> {
    scope: Scope,
    names: Vec<(usize, &'a str)>,
}

struct Splicer<'a, 'f> {
    builder: Builder<'f, 'a>,
    plans: &'f Plans,
    layout: &'f Layout<'f>,
    frames: Vec<Frame<'a>>,
    /// The temps declared at the top of the program.
    program_vars: Vec<(usize, &'a str)>,
    /// The functions called in place being walked, by node.
    callees: Vec<NodeId>,
    /// The lowered `<Show>` elements that are roots themselves, built.
    built_shows: rustc_hash::FxHashSet<NodeId>,
    /// The `<Show>` callback bodies a consequent is, by span.
    callback_bodies: &'f FxHashMap<(u32, u32), RootKey>,
    captures: Captures<'f>,
    spliced: usize,
}

/// Where each `const _self$ = this;` goes, by place.
#[derive(Default)]
struct Captures<'f> {
    function_tops: FxHashMap<NodeId, &'f str>,
    before_statements: FxHashMap<NodeId, &'f str>,
    wraps: FxHashMap<RootKey, &'f str>,
}

impl<'f> Captures<'f> {
    fn of(layout: &'f Layout<'_>) -> Self {
        let mut captures = Self::default();
        for capture in &layout.captures {
            let name = capture.name.as_str();
            match capture.placement {
                CapturePlacement::FunctionTop(node) => {
                    captures.function_tops.insert(node, name);
                }
                CapturePlacement::BeforeStatement(node) => {
                    captures.before_statements.insert(node, name);
                }
                CapturePlacement::Wrap(root) => {
                    captures.wraps.insert(root, name);
                }
                // SSR lowers a class property arrow's body as the arrow's: its capture is the
                // arrow's own.
                CapturePlacement::ArrowField(_) => unreachable!("not an SSR placement"),
            }
        }
        captures
    }
}

/// A root built at its site.
struct Taken<'a> {
    key: RootKey,
    /// It holds other roots.
    nested: bool,
    built: Built<'a>,
}

impl<'a, 'f> Splicer<'a, 'f> {
    /// Builds the root `expression` is, if it is one, moving its hole expressions out of it
    /// (the roots nested in them stay raw, for the walk over the output to lower); the temps of
    /// the templates it lowers in place are declared where `Scope.push` puts them.
    fn take(&mut self, expression: &mut Expression<'a>) -> Option<Taken<'a>> {
        let (node, span) = match expression {
            Expression::JSXElement(element) => (element.node_id(), element.span),
            Expression::JSXFragment(fragment) => (fragment.node_id(), fragment.span),
            _ => return None,
        };
        // A lowered `<Show>` left in its ternary's consequent stands for the root of its
        // children (once the root it is itself, its wrapper fragment, was built); a callback's
        // body there is a root of its own.
        let show = !self.builder.shows.is_empty() && self.builder.shows.contains(&node);
        let show_body = show
            && (self.built_shows.contains(&node)
                || !self.layout.roots.contains_key(&RootKey::Jsx(node)));
        let key = if show_body {
            RootKey::ShowBody { show: node }
        } else if !self.callback_bodies.is_empty()
            && let Some(&key) = self.callback_bodies.get(&(span.start, span.end))
        {
            key
        } else {
            RootKey::Jsx(node)
        };
        let layout = self.layout.roots.get(&key)?;
        if show && !show_body {
            self.built_shows.insert(node);
        }
        self.spliced += 1;
        let nested = !self.plans.root(key).nested.is_empty();
        let built = build_node(&mut self.builder, layout, expression, show_body);
        for name in &built.bare {
            self.declare(built.order, name);
        }
        Some(Taken { key, nested, built })
    }

    /// A root's value where it is, its temps declared where `Scope.push` puts them, in its
    /// `this` capture when it makes one: `(() => { const _self$ = this; return value; })()`.
    fn in_place(&mut self, key: RootKey, built: Built<'a>) -> Expression<'a> {
        for (name, _) in &built.temps {
            self.declare(built.order, name);
        }
        let span = built.span;
        let value = built.in_place(self.builder.ast);
        match self.captures.wraps.get(&key) {
            Some(name) => iife(
                self.builder.ast,
                span,
                vec![const_this(self.builder.ast, span, name)],
                value,
            ),
            None => value,
        }
    }

    /// A statement root's value, and the temps to declare before its statement (walked for the
    /// roots left raw in them). A root that makes a `this` capture wraps its value in it, whose
    /// arrow, the first function body legacy's walk enters, takes the temps: at its top, before
    /// the capture.
    fn hoisted(
        &mut self,
        key: RootKey,
        nested: bool,
        mut built: Built<'a>,
    ) -> (Expression<'a>, Option<Statement<'a>>) {
        let ast = self.builder.ast;
        let mut temps = built.declaration(ast);
        match self.captures.wraps.get(&key) {
            // The capture's arrow takes the temps: the roots left raw in them lower in place
            // there, their temps declared at its top.
            Some(&name) => {
                let span = built.span;
                let mut statements: Vec<Statement<'a>> = Vec::with_capacity(3);
                if let Some(mut temps) = temps {
                    if nested {
                        self.enter(Scope::FunctionBody);
                        self.visit_statement(&mut temps);
                        let names = self.leave();
                        statements.extend(solid_emit_ssr::build::bare_vars(ast, &names));
                    }
                    statements.push(temps);
                }
                statements.push(const_this(ast, span, name));
                (iife(ast, span, statements, built.value), None)
            }
            None => {
                // The roots left raw in the temps, lowered where they are declared.
                if nested && let Some(temps) = &mut temps {
                    self.visit_statement(temps);
                }
                (built.value, temps)
            }
        }
    }

    /// Lowers the roots initializing `declaration`'s declarators; returns the statements to
    /// insert before it: a root's temps as one `var`, the declarators before it split into
    /// their own statement first, since the temps may read them.
    fn var_inits(
        &mut self,
        declaration: &mut VariableDeclaration<'a>,
        exported: bool,
    ) -> Vec<Statement<'a>> {
        let ast = self.builder.ast;
        let mut before = Vec::new();
        let mut index = 0;
        while index < declaration.declarations.len() {
            let built = match &mut declaration.declarations[index].init {
                Some(init) => self.take(init),
                None => None,
            };
            if let Some(Taken { key, nested, built }) = built {
                let (value, temps) = self.hoisted(key, nested, built);
                if let Some(temps) = temps {
                    if index > 0 {
                        let mut split = ArenaVec::with_capacity_in(index, ast);
                        split.extend(declaration.declarations.drain(..index));
                        let split = VariableDeclaration::boxed(
                            declaration.span,
                            declaration.kind,
                            split,
                            false,
                            ast,
                        );
                        before.push(if exported {
                            Statement::ExportDeclaration(ExportDeclaration::boxed(
                                declaration.span,
                                Declaration::VariableDeclaration(split),
                                ast,
                            ))
                        } else {
                            Statement::VariableDeclaration(split)
                        });
                        index = 0;
                    }
                    before.push(temps);
                }
                declaration.declarations[index].init = Some(value);
            }
            index += 1;
        }
        before
    }

    /// The capture placed at the top of this function, if any.
    fn function_top(&self, function: NodeId) -> Option<&'f str> {
        if self.captures.function_tops.is_empty() {
            return None;
        }
        self.captures.function_tops.get(&function).copied()
    }

    fn enter(&mut self, scope: Scope) {
        self.frames.push(Frame {
            scope,
            names: Vec::new(),
        });
    }

    /// Leaves a scope: the names it declares, in the order legacy pushed them.
    fn leave(&mut self) -> Vec<&'a str> {
        let frame = self.frames.pop().expect("entered");
        ordered(frame.names)
    }

    /// Declares a root's temp (`order` is when the root was lowered) where Babel's `Scope.push`
    /// puts it: the innermost block-like scope, outside a function for its parameters, the
    /// enclosing function for a switch, else the program.
    fn declare(&mut self, order: usize, name: &'a str) {
        let mut index = self.frames.len();
        while index > 0 {
            index -= 1;
            match self.frames[index].scope {
                Scope::Params => {}
                Scope::Switch => {
                    let target = self.frames[..index].iter().rposition(|frame| {
                        matches!(
                            frame.scope,
                            Scope::FunctionBody | Scope::ArrowExpression | Scope::Field
                        )
                    });
                    match target {
                        Some(target) => self.frames[target].names.push((order, name)),
                        None => self.program_vars.push((order, name)),
                    }
                    return;
                }
                Scope::FunctionBody | Scope::ArrowExpression | Scope::Block | Scope::Field => {
                    self.frames[index].names.push((order, name));
                    return;
                }
            }
        }
        self.program_vars.push((order, name));
    }

    fn program_vars(&mut self) -> Vec<&'a str> {
        ordered(std::mem::take(&mut self.program_vars))
    }

    /// Unshifts `var <names>;` into a statement list.
    fn unshift(&self, statements: &mut ArenaVec<'a, Statement<'a>>, names: &[&str]) {
        if let Some(declaration) = solid_emit_ssr::build::bare_vars(self.builder.ast, names) {
            statements.insert(0, declaration);
        }
    }

    /// Declares a loop scope's temps in its body, which becomes a block.
    fn unshift_into_loop(&self, body: &mut Statement<'a>, names: &[&str]) {
        let Some(declaration) = solid_emit_ssr::build::bare_vars(self.builder.ast, names) else {
            return;
        };
        if let Statement::BlockStatement(block) = body {
            block.body.insert(0, declaration);
            return;
        }
        let span = body.span();
        let original = body.take_in(self.builder.ast);
        let mut statements = ArenaVec::with_capacity_in(2, self.builder.ast);
        statements.push(declaration);
        statements.push(original);
        *body =
            Statement::BlockStatement(BlockStatement::boxed(span, statements, self.builder.ast));
    }
}

/// A scope's names, by when their roots were lowered (a stable sort: a root's own names keep
/// their order).
fn ordered(mut names: Vec<(usize, &str)>) -> Vec<&str> {
    names.sort_by_key(|(order, _)| *order);
    names.into_iter().map(|(_, name)| name).collect()
}

/// `return value;` as a function body, every node spanned `span`.
fn return_body<'a>(
    ast: &AstBuilder<'a>,
    span: oxc_span::Span,
    mut statements: ArenaVec<'a, Statement<'a>>,
    value: Expression<'a>,
) -> ArenaBox<'a, FunctionBody<'a>> {
    statements.push(Statement::new_return_statement(span, Some(value), ast));
    FunctionBody::boxed(span, ArenaVec::new_in(ast), statements, ast)
}

type ArenaBox<'a, T> = oxc_allocator::Box<'a, T>;

impl<'a> VisitMut<'a> for Splicer<'a, '_> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        if let Expression::CallExpression(call) = expression {
            // Babel's `Scope.push` gives an arrow called in place its temps as parameters.
            let callee = match &call.callee {
                Expression::ArrowFunctionExpression(arrow)
                    if call.arguments.len() <= arrow.params.items.len() =>
                {
                    Some(arrow.node_id())
                }
                Expression::FunctionExpression(function)
                    if function.id.is_none()
                        && call.arguments.len() <= function.params.items.len() =>
                {
                    Some(function.node_id())
                }
                _ => None,
            };
            if let Some(callee) = callee {
                self.callees.push(callee);
                walk_mut::walk_expression(self, expression);
                self.callees.pop();
                return;
            }
        }
        if let Some(Taken { key, nested, built }) = self.take(expression) {
            *expression = self.in_place(key, built);
            // The deferred walk over the output lowers the roots left raw in it.
            if nested {
                walk_mut::walk_expression(self, expression);
            }
            return;
        }
        walk_mut::walk_expression(self, expression);
    }

    fn visit_statements(&mut self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        let ast = self.builder.ast;
        let mut body = ArenaVec::with_capacity_in(statements.len(), ast);
        for mut statement in statements.drain(..) {
            // A class method's capture goes before the statement and the temps hoisted before it.
            if !self.captures.before_statements.is_empty()
                && let Some(name) = self.captures.before_statements.get(&statement.node_id())
            {
                body.push(const_this(ast, statement.span(), name));
            }
            // The statements placed before it: declarators split off and the hoisted temps.
            let before = match &mut statement {
                Statement::VariableDeclaration(declaration) => self.var_inits(declaration, false),
                Statement::ExportDeclaration(export) => match &mut export.declaration {
                    Declaration::VariableDeclaration(declaration) => {
                        self.var_inits(declaration, true)
                    }
                    _ => Vec::new(),
                },
                // A `return` of a root (in source or in a generated function) hoists its temps.
                Statement::ReturnStatement(statement) => match &mut statement.argument {
                    Some(argument) => match self.take(argument) {
                        Some(Taken { key, nested, built }) => {
                            let (value, temps) = self.hoisted(key, nested, built);
                            statement.argument = Some(value);
                            temps.into_iter().collect()
                        }
                        None => Vec::new(),
                    },
                    None => Vec::new(),
                },
                _ => Vec::new(),
            };
            body.extend(before);
            self.visit_statement(&mut statement);
            body.push(statement);
        }
        *statements = body;
    }

    fn visit_function(&mut self, function: &mut Function<'a>, _flags: ScopeFlags) {
        self.enter(Scope::Params);
        self.visit_formal_parameters(&mut function.params);
        self.leave();
        self.enter(Scope::FunctionBody);
        if let Some(body) = &mut function.body {
            self.visit_function_body(body);
        }
        let names = self.leave();
        let capture = self.function_top(function.node_id());
        let span = function.span;
        if let Some(body) = &mut function.body {
            // The capture goes at the top, and the temps above it.
            if let Some(name) = capture {
                body.statements
                    .insert(0, const_this(self.builder.ast, span, name));
            }
            self.unshift(&mut body.statements, &names);
        }
    }

    fn visit_arrow_function_expression(&mut self, arrow: &mut ArrowFunctionExpression<'a>) {
        self.enter(Scope::Params);
        self.visit_formal_parameters(&mut arrow.params);
        self.leave();
        let expression = arrow.is_expression();
        self.enter(if expression {
            Scope::ArrowExpression
        } else {
            Scope::FunctionBody
        });
        self.visit_arrow_function_body(&mut arrow.body);
        let mut names = self.leave();
        if let Some(name) = self.function_top(arrow.node_id()) {
            // Babel's `ensureBlock`, the capture at the top, and the temps above it.
            if let Some(value) = arrow.get_expression_mut() {
                let span = value.span();
                let value = value.take_in(self.builder.ast);
                arrow.body = ArrowFunctionBody::FunctionBody(return_body(
                    self.builder.ast,
                    span,
                    ArenaVec::new_in(self.builder.ast),
                    value,
                ));
            }
            if let ArrowFunctionBody::FunctionBody(body) = &mut arrow.body {
                body.statements
                    .insert(0, const_this(self.builder.ast, arrow.span, name));
                self.unshift(&mut body.statements, &std::mem::take(&mut names));
            }
        }
        if names.is_empty() {
            return;
        }
        if expression && self.callees.contains(&arrow.node_id()) {
            let span = arrow.span;
            for name in names {
                let pattern = BindingPattern::new_binding_identifier(
                    span,
                    oxc_str::Ident::from_str_in(name, self.builder.ast),
                    self.builder.ast,
                );
                arrow.params.items.push(FormalParameter::new(
                    span,
                    ArenaVec::new_in(self.builder.ast),
                    pattern,
                    None,
                    None,
                    false,
                    None,
                    false,
                    false,
                    self.builder.ast,
                ));
            }
            return;
        }
        if let Some(value) = arrow.get_expression_mut() {
            // Babel's `ensureBlock`: `() => value` becomes `{ var …; return value; }`.
            let span = value.span();
            let value = value.take_in(self.builder.ast);
            let mut statements = ArenaVec::with_capacity_in(2, self.builder.ast);
            statements.extend(solid_emit_ssr::build::bare_vars(self.builder.ast, &names));
            arrow.body = ArrowFunctionBody::FunctionBody(return_body(
                self.builder.ast,
                span,
                statements,
                value,
            ));
        } else if let ArrowFunctionBody::FunctionBody(body) = &mut arrow.body {
            self.unshift(&mut body.statements, &names);
        }
    }

    fn visit_block_statement(&mut self, block: &mut BlockStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_block_statement(self, block);
        let names = self.leave();
        self.unshift(&mut block.body, &names);
    }

    fn visit_static_block(&mut self, block: &mut StaticBlock<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_static_block(self, block);
        let names = self.leave();
        self.unshift(&mut block.body, &names);
    }

    fn visit_switch_statement(&mut self, statement: &mut SwitchStatement<'a>) {
        self.enter(Scope::Switch);
        walk_mut::walk_switch_statement(self, statement);
        self.leave();
    }

    fn visit_for_statement(&mut self, statement: &mut ForStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_for_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    fn visit_for_in_statement(&mut self, statement: &mut ForInStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_for_in_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    fn visit_for_of_statement(&mut self, statement: &mut ForOfStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_for_of_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    fn visit_while_statement(&mut self, statement: &mut WhileStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_while_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    fn visit_do_while_statement(&mut self, statement: &mut DoWhileStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_do_while_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    /// `lower_class_field_value`: an arrow's expression body is walked as the arrow's scope and
    /// becomes a block, its temps declared there; an arrow's block body is left to the walk of
    /// the code after the class (it holds no root of this walk); the key and decorators are not
    /// walked.
    fn visit_property_definition(&mut self, property: &mut PropertyDefinition<'a>) {
        let span = property.span;
        match &mut property.value {
            Some(Expression::ArrowFunctionExpression(arrow)) if arrow.is_expression() => {
                self.enter(Scope::Field);
                let value = arrow.get_expression_mut().expect("an expression body");
                self.visit_expression(value);
                let names = self.leave();
                let value = value.take_in(self.builder.ast);
                let mut statements = ArenaVec::with_capacity_in(3, self.builder.ast);
                // `lower_class_field_value`: the capture, then the temps.
                if let Some(name) = self.function_top(arrow.node_id()) {
                    statements.push(const_this(self.builder.ast, span, name));
                }
                statements.extend(solid_emit_ssr::build::bare_vars(self.builder.ast, &names));
                arrow.body = ArrowFunctionBody::FunctionBody(return_body(
                    self.builder.ast,
                    span,
                    statements,
                    value,
                ));
            }
            Some(value) => self.visit_expression(value),
            None => {}
        }
    }
}
