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
use oxc_span::{GetSpan, Span};
use oxc_syntax::node::NodeId;
use oxc_syntax::scope::ScopeFlags;
use rustc_hash::FxHashMap;
use solid_emit_ssr::hoist::{self, Home, Registry};
use solid_emit_ssr::{
    Builder, Built, Layout, Refusal, SsrEmitter, SsrOptions, build_node, build_prelude, const_this,
    iife,
};
use solid_kernel::{Imports, Names};
use solid_plan::{CapturePlacement, Plans, RootKey, Unsupported};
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
    let extents = cx.facts.jsx().extents();
    let layout = match emitter.layout(plans, extents, &mut names, &mut imports, source) {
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

    super::anchor_coverage_pragmas(module, plans);
    let memo = options.memo_wrapper.map(|memo| format!("_${memo}"));
    let mut wont_escape = rustc_hash::FxHashSet::default();
    // The lowered `<Show>` elements whose children are a root of their own, and the callback
    // bodies that are, by their JSX node.
    let mut shows = rustc_hash::FxHashSet::default();
    let mut callback_bodies = FxHashMap::default();
    for (key, root) in &plans.roots {
        match key {
            RootKey::ShowBody { show } => {
                shows.insert(*show);
            }
            RootKey::ShowCallbackBody { .. } => {
                callback_bodies.insert(root.jsx, *key);
            }
            RootKey::Jsx(_) => {}
        }
    }
    // The ones that are not roots of their own: a `<Show>` that is one (its wrapper fragment,
    // `<>{ternary}</>`) is escaped as that fragment wherever it is met.
    let consequents: rustc_hash::FxHashSet<NodeId> = shows
        .iter()
        .copied()
        .filter(|show| !plans.roots.contains_key(&RootKey::Jsx(*show)))
        .collect();
    let mut registry = Registry::default();
    if options.hoist_props {
        for capture in &layout.captures {
            let node = match capture.placement {
                CapturePlacement::FunctionTop(node) | CapturePlacement::BeforeStatement(node) => {
                    Some(node)
                }
                CapturePlacement::Wrap(_) | CapturePlacement::ArrowField(_) => None,
            };
            registry.capture(
                oxc_str::Ident::from_str_in(&capture.name, &cx.ast).as_str(),
                node,
            );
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
            consequents: &consequents,
            this_names: &layout.this_names,
            props: options.hoist_props.then_some(&mut registry),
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
        unlaid: None,
        namespaces: 0,
        in_class_field: false,
    };
    splicer.visit_program(&mut module.program);
    // A root the output drops is never laid out, and every root in it is: anything else is a
    // mistake in what the layout drops, an internal error rather than printed.
    if let Some(span) = splicer.unlaid {
        cx.unsupported = Some(Unsupported::internal(
            span,
            "a root in the output with no layout",
        ));
        return;
    }
    if splicer.spliced != layout.roots.len() {
        cx.unsupported = Some(Unsupported::internal(
            Span::default(),
            "a root laid out and not in the output",
        ));
        return;
    }
    let program_vars = splicer.program_vars();
    drop(splicer);

    // `hoistProps` reads the spliced output: what each getter closes over, in its order.
    let shapes = if registry.has_getters() {
        let commented = module
            .program
            .comments
            .iter()
            .map(|comment| comment.attached_to)
            .collect();
        let hoist_cx = hoist::Context {
            scoping: &cx.facts.scoping,
            taken: &is_taken,
            commented,
            dev: options.dev,
        };
        hoist::hoist_props(&cx.ast, &mut module.program, &registry, &hoist_cx)
    } else {
        Vec::new()
    };
    let prelude = build_prelude(&cx.ast, &imports, &layout, &program_vars, shapes);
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
    /// A `var` declared here is scoped to it: a function's or a class static block's.
    var_scope: bool,
    /// The frame is inside a namespace, whose body scopes a `var` outside any function.
    namespace: bool,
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
    /// The `<Show>` callback bodies a consequent is, by their JSX node.
    callback_bodies: &'f FxHashMap<NodeId, RootKey>,
    captures: Captures<'f>,
    spliced: usize,
    /// A root met in the output with no layout.
    unlaid: Option<Span>,
    /// The namespaces around the walk.
    namespaces: usize,
    /// The walk is in a class property's value (not an arrow's): a capture arrow there is a
    /// function to `hoistProps`.
    in_class_field: bool,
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
        let node = match expression {
            Expression::JSXElement(element) => element.node_id(),
            Expression::JSXFragment(fragment) => fragment.node_id(),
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
            && let Some(&key) = self.callback_bodies.get(&node)
        {
            key
        } else {
            RootKey::Jsx(node)
        };
        let Some(layout) = self.layout.roots.get(&key) else {
            // Every root in the output is laid out.
            self.unlaid.get_or_insert(expression.span());
            return None;
        };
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
            Some(name) => {
                let capture = const_this(self.builder.ast, span, name);
                self.capture_arrow(span, vec![capture], value)
            }
            None => value,
        }
    }

    /// `(() => { ...statements; return value; })()` around a root with no function parent:
    /// module-level code to `hoistProps`, unless it is a class property's value.
    fn capture_arrow(
        &mut self,
        span: oxc_span::Span,
        statements: Vec<Statement<'a>>,
        value: Expression<'a>,
    ) -> Expression<'a> {
        if !self.in_class_field
            && let Some(props) = self.builder.props.as_deref_mut()
        {
            props.transparent(span);
        }
        iife(self.builder.ast, span, statements, value)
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
                (self.capture_arrow(span, statements, built.value), None)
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
                        let mut split = if exported {
                            Statement::ExportDeclaration(ExportDeclaration::boxed(
                                declaration.span,
                                Declaration::VariableDeclaration(split),
                                ast,
                            ))
                        } else {
                            Statement::VariableDeclaration(split)
                        };
                        // The statement is walked after this; the declarators split off are
                        // not, so the roots in them (and in their roots' output) lower here.
                        self.visit_statement(&mut split);
                        before.push(split);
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
        let var_scope = matches!(
            scope,
            Scope::FunctionBody | Scope::ArrowExpression | Scope::Field
        );
        self.enter_scoping(scope, var_scope);
    }

    /// Enters a scope, `var_scope` when a `var` declared in it is scoped to it.
    fn enter_scoping(&mut self, scope: Scope, var_scope: bool) {
        self.frames.push(Frame {
            scope,
            names: Vec::new(),
            var_scope,
            namespace: self.namespaces > 0,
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
                        Some(target) => self.declare_in(target, order, name),
                        None => self.declare_in_program(order, name),
                    }
                    return;
                }
                Scope::FunctionBody | Scope::ArrowExpression | Scope::Block | Scope::Field => {
                    self.declare_in(index, order, name);
                    return;
                }
            }
        }
        self.declare_in_program(order, name);
    }

    fn declare_in(&mut self, index: usize, order: usize, name: &'a str) {
        self.frames[index].names.push((order, name));
        if let Some(props) = self.builder.props.as_deref_mut() {
            // Where the `var` is scoped: a function's (a static block's, a namespace's), or the
            // program's.
            let home = if self.frames[..=index].iter().any(|frame| frame.var_scope)
                || self.frames[index].namespace
            {
                Home::Function
            } else {
                Home::Program
            };
            props.bare_temp(name, order, home);
        }
    }

    fn declare_in_program(&mut self, order: usize, name: &'a str) {
        self.program_vars.push((order, name));
        if let Some(props) = self.builder.props.as_deref_mut() {
            props.bare_temp(name, order, Home::Program);
        }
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
            // A generated arrow (the dummy node, like every node the output creates) is never
            // a source callee.
            if let Some(callee) = callee.filter(|callee| *callee != NodeId::DUMMY) {
                self.callees.push(callee);
                walk_mut::walk_expression(self, expression);
                self.callees.pop();
                return;
            }
        }
        if let Some(Taken { key, nested, built }) = self.take(expression) {
            *expression = self.in_place(key, built);
            // The deferred walk over the output lowers the roots left raw in it, the value itself
            // when it is a root as written (a fragment's or a `<Show>` body's one child).
            if nested {
                if matches!(
                    expression,
                    Expression::JSXElement(_) | Expression::JSXFragment(_)
                ) {
                    self.visit_expression(expression);
                } else {
                    walk_mut::walk_expression(self, expression);
                }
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
        // Babel's `Scope.push` gives an arrow called in place its temps as parameters, a capture
        // at its top or not.
        let parameters = expression && self.callees.contains(&arrow.node_id());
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
                if !parameters {
                    self.unshift(&mut body.statements, &std::mem::take(&mut names));
                }
            }
        }
        if names.is_empty() {
            return;
        }
        if parameters {
            if let Some(props) = self.builder.props.as_deref_mut() {
                props.parameters(&names);
            }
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
        self.enter_scoping(Scope::Block, true);
        walk_mut::walk_static_block(self, block);
        let names = self.leave();
        self.unshift(&mut block.body, &names);
    }

    fn visit_ts_namespace_declaration(&mut self, declaration: &mut TSNamespaceDeclaration<'a>) {
        self.namespaces += 1;
        walk_mut::walk_ts_namespace_declaration(self, declaration);
        self.namespaces -= 1;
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
        // The decorators and a computed key hold roots like any other expression, before the
        // value.
        for decorator in &mut property.decorators {
            self.visit_decorator(decorator);
        }
        self.visit_property_key(&mut property.key);
        let outer = std::mem::replace(&mut self.in_class_field, true);
        match &mut property.value {
            Some(Expression::ArrowFunctionExpression(arrow)) if arrow.is_expression() => {
                self.enter(Scope::Params);
                self.visit_formal_parameters(&mut arrow.params);
                self.leave();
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
        self.in_class_field = outer;
    }
}
