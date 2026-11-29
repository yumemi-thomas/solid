//! The JSX pass: lowers every JSX root to the output mode's code.
//!
//! Every decision was made before this pass runs: the plans (`solid_plan::build`) on the
//! untouched tree, and the emitter's layout, computed here in the order legacy lowers roots
//! ([`solid_plan::traverse`]) with one shared `Names` and `Imports` before anything changes.
//! Only then are the roots built and spliced into the tree, each at its site (a nested root
//! when the expression holding it is moved into its parent's output), and the helper imports
//! and template declarations prepended.
//!
//! If the emitter refuses a module, nothing changes: the pass records why in
//! [`PassCx::unsupported`] (or reports the compile error) and returns.

use oxc_allocator::TakeIn;
use oxc_allocator::Vec as ArenaVec;
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::GetSpan;
use oxc_span::Span;
use oxc_syntax::node::NodeId;
use oxc_syntax::scope::ScopeFlags;
use rustc_hash::FxHashMap;
use solid_emit_dom::{
    DomEmitter, DomOptions, Layout, Nested, Refusal, Sources, build_delegate_events, build_node,
    build_prelude, const_this, iife, return_body,
};
use solid_kernel::{Imports, Names};
use solid_plan::{CapturePlacement, Plans, RootKey, RootSite};
use solid_semantic::Needs;
use solid_syntax::Module;

use crate::{Pass, PassCx};

pub struct Jsx<'o> {
    pub dom: DomOptions<'o>,
}

impl Pass for Jsx<'_> {
    fn name(&self) -> &'static str {
        "jsx"
    }

    fn needs(&self) -> Needs {
        Needs::JSX
            | Needs::STATIC_VALUES
            | Needs::TAKEN_NAMES
            | Needs::BUILTIN_SHADOWING
            | Needs::SHOW
            | Needs::PLANS
    }

    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>) {
        let plans = cx.plans.expect("the jsx pass reads the plans");
        let emitter = DomEmitter::new(&self.dom);
        let taken = cx.facts.taken_names();
        let is_taken = |name: &str| taken.contains(name);
        let mut names = Names::new(&is_taken);
        let mut imports = Imports::default();
        let source = module.source();
        let layout = match emitter.layout(&module.program, plans, &mut names, &mut imports, source)
        {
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

        let memo = self.dom.memo_wrapper.map(|memo| format!("_${memo}"));
        let mut splicer = Splicer {
            ast: &cx.ast,
            plans,
            layout: &layout,
            memo: memo.as_deref(),
            spliced: 0,
            captures: Captures::of(&layout),
        };
        splicer.visit_program(&mut module.program);
        debug_assert_eq!(splicer.spliced, plans.roots.len(), "every root is spliced");

        if let Some(statement) = build_delegate_events(&cx.ast, &layout) {
            module.program.body.push(statement);
        }
        let prelude = build_prelude(&cx.ast, &imports, &layout);
        if !prelude.is_empty() {
            let body = &mut module.program.body;
            let mut statements = ArenaVec::with_capacity_in(prelude.len() + body.len(), &cx.ast);
            statements.extend(prelude);
            statements.extend(body.drain(..));
            *body = statements;
        }
        cx.mark_changed();
    }
}

/// A root's nodes, built at its site.
struct Spliced<'a> {
    key: RootKey,
    site: RootSite,
    span: Span,
    value: Expression<'a>,
    setup: Vec<Statement<'a>>,
}

/// Where each `const _self$ = this;` goes, by place.
#[derive(Default)]
struct Captures<'f> {
    function_tops: FxHashMap<NodeId, &'f str>,
    before_statements: FxHashMap<NodeId, &'f str>,
    wraps: FxHashMap<RootKey, &'f str>,
    arrow_fields: FxHashMap<RootKey, &'f str>,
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
                CapturePlacement::ArrowField(root) => {
                    captures.arrow_fields.insert(root, name);
                }
            }
        }
        captures
    }
}

struct Splicer<'a, 'f> {
    ast: &'f AstBuilder<'a>,
    plans: &'f Plans,
    layout: &'f Layout<'f>,
    memo: Option<&'f str>,
    spliced: usize,
    captures: Captures<'f>,
}

impl<'a> Splicer<'a, '_> {
    /// Builds the root `expression` is, moving its hole expressions out of it (and building
    /// the roots nested in them).
    fn take(&mut self, expression: &mut Expression<'a>) -> Option<Spliced<'a>> {
        let node = match expression {
            Expression::JSXElement(element) => element.node_id(),
            Expression::JSXFragment(fragment) => fragment.node_id(),
            _ => return None,
        };
        let key = RootKey::Jsx(node);
        let (ast, memo, layout) = (self.ast, self.memo, self.layout);
        let node = layout.roots.get(&key)?;
        let root = self.plans.root(key);
        let site = root.site;
        let mut nested = Vec::new();
        nested_spans(self.plans, root, &mut nested);
        let mut sources = Sources::new(expression, ast, self, nested, layout);
        let built = build_node(ast, node, memo, &mut sources);
        self.spliced += 1;
        Some(Spliced {
            key,
            site,
            span: built.span,
            value: built.value,
            setup: built.setup,
        })
    }

    /// A root's value in its capture, when the root wraps one:
    /// `(() => { const _self$ = this; return value; })()`, spanned `span`.
    fn wrapped(&self, key: RootKey, span: Span, value: Expression<'a>) -> Expression<'a> {
        match self.captures.wraps.get(&key) {
            Some(name) => iife(
                self.ast,
                span,
                vec![const_this(self.ast, span, name)],
                value,
            ),
            None => value,
        }
    }

    /// The value of a root lowered in place: its setup in an arrow called at once, spanned
    /// `span`.
    fn in_place(&self, built: Spliced<'a>, span: Span) -> Expression<'a> {
        if built.setup.is_empty() {
            built.value
        } else {
            iife(self.ast, span, built.setup, built.value)
        }
    }

    /// Lowers the roots initializing `declaration`'s declarators; returns the statements to
    /// insert before it. A root with setup splits the declarators before it into their own
    /// statement first, since the setup may read them.
    fn var_inits(
        &mut self,
        declaration: &mut VariableDeclaration<'a>,
        exported: bool,
    ) -> Vec<Statement<'a>> {
        let mut before = Vec::new();
        let mut index = 0;
        while index < declaration.declarations.len() {
            let built = match &mut declaration.declarations[index].init {
                Some(init) => self.take(init),
                None => None,
            };
            if let Some(built) = built {
                debug_assert!(matches!(built.site, RootSite::VarInit { .. }));
                if index > 0 && !built.setup.is_empty() {
                    let mut split = ArenaVec::with_capacity_in(index, self.ast);
                    split.extend(declaration.declarations.drain(..index));
                    let split = VariableDeclaration::boxed(
                        declaration.span,
                        declaration.kind,
                        split,
                        false,
                        self.ast,
                    );
                    before.push(if exported {
                        Statement::ExportDeclaration(ExportDeclaration::boxed(
                            declaration.span,
                            Declaration::VariableDeclaration(split),
                            self.ast,
                        ))
                    } else {
                        Statement::VariableDeclaration(split)
                    });
                    index = 0;
                }
                before.extend(built.setup);
                let value = self.wrapped(built.key, built.span, built.value);
                declaration.declarations[index].init = Some(value);
            }
            index += 1;
        }
        before
    }
}

/// The spans of the roots in `root`'s expressions: its nested roots, and theirs for a root built
/// from the same expressions (a lowered `<Show>`'s consequent).
fn nested_spans(plans: &Plans, root: &solid_plan::Root, spans: &mut Vec<Span>) {
    for &key in &root.nested {
        let nested = plans.root(key);
        spans.push(nested.span);
        if matches!(
            key,
            RootKey::ShowBody { .. } | RootKey::ShowCallbackBody { .. }
        ) {
            nested_spans(plans, nested, spans);
        }
    }
}

impl<'a> Nested<'a> for Splicer<'a, '_> {
    fn splice(&mut self, expression: &mut Expression<'a>) {
        self.visit_expression(expression);
    }

    fn splice_statements(&mut self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        self.visit_statements(statements);
    }

    fn built_in_place(&mut self) {
        self.spliced += 1;
    }

    fn build(&mut self, mut root: Expression<'a>) -> solid_emit_dom::Built<'a> {
        let built = self.take(&mut root).expect("a planned root");
        solid_emit_dom::Built {
            value: built.value,
            setup: built.setup,
            span: built.span,
        }
    }
}

impl<'a> VisitMut<'a> for Splicer<'a, '_> {
    fn visit_statements(&mut self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        let mut body = ArenaVec::with_capacity_in(statements.len(), self.ast);
        for mut statement in statements.drain(..) {
            // A class method's capture goes before the statement and the setup hoisted before it.
            if let Some(name) = self.captures.before_statements.get(&statement.node_id()) {
                body.push(const_this(self.ast, statement.span(), name));
            }
            match &mut statement {
                Statement::VariableDeclaration(declaration) => {
                    body.extend(self.var_inits(declaration, false));
                }
                Statement::ExportDeclaration(export) => {
                    if let Declaration::VariableDeclaration(declaration) = &mut export.declaration {
                        body.extend(self.var_inits(declaration, true));
                    }
                }
                Statement::ReturnStatement(statement) => {
                    if let Some(argument) = &mut statement.argument
                        && let Some(built) = self.take(argument)
                    {
                        debug_assert!(matches!(built.site, RootSite::Return { .. }));
                        body.extend(built.setup);
                        statement.argument = Some(self.wrapped(built.key, built.span, built.value));
                    }
                }
                _ => {}
            }
            self.visit_statement(&mut statement);
            body.push(statement);
        }
        *statements = body;
    }

    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        if let Some(built) = self.take(expression) {
            debug_assert_eq!(built.site, RootSite::Expression);
            let (key, span) = (built.key, built.span);
            let value = self.in_place(built, span);
            *expression = self.wrapped(key, span, value);
            return;
        }
        walk_mut::walk_expression(self, expression);
    }

    fn visit_function(&mut self, function: &mut Function<'a>, flags: ScopeFlags) {
        walk_mut::walk_function(self, function, flags);
        if let Some(name) = self.captures.function_tops.get(&function.node_id())
            && let Some(body) = &mut function.body
        {
            body.statements
                .insert(0, const_this(self.ast, function.span, name));
        }
    }

    fn visit_arrow_function_expression(&mut self, arrow: &mut ArrowFunctionExpression<'a>) {
        walk_mut::walk_arrow_function_expression(self, arrow);
        if let Some(name) = self.captures.function_tops.get(&arrow.node_id()) {
            // Babel's `ensureBlock`: `() => value` becomes `() => { return value; }`.
            if let Some(expression) = arrow.get_expression_mut() {
                let span = expression.span();
                let value = expression.take_in(self.ast);
                arrow.body =
                    ArrowFunctionBody::FunctionBody(return_body(self.ast, span, Vec::new(), value));
            }
            if let ArrowFunctionBody::FunctionBody(body) = &mut arrow.body {
                body.statements
                    .insert(0, const_this(self.ast, arrow.span, name));
            }
        }
    }

    fn visit_property_definition(&mut self, property: &mut PropertyDefinition<'a>) {
        let span = property.span;
        match &mut property.value {
            Some(value @ (Expression::JSXElement(_) | Expression::JSXFragment(_))) => {
                if let Some(built) = self.take(value) {
                    debug_assert!(matches!(built.site, RootSite::ClassField { .. }));
                    let key = built.key;
                    let in_place = self.in_place(built, span);
                    *value = self.wrapped(key, span, in_place);
                }
            }
            Some(Expression::ArrowFunctionExpression(arrow))
                if matches!(arrow.get_expression(), Some(Expression::JSXElement(_))) =>
            {
                let body = arrow.get_expression_mut().and_then(|body| self.take(body));
                if let Some(built) = body {
                    debug_assert!(matches!(built.site, RootSite::ArrowClassField { .. }));
                    let body = match self.captures.arrow_fields.get(&built.key) {
                        // The capture first, the setup then in an arrow called in place.
                        Some(name) => {
                            let capture = const_this(self.ast, span, name);
                            let value = self.in_place(built, span);
                            return_body(self.ast, span, vec![capture], value)
                        }
                        None => return_body(self.ast, span, built.setup, built.value),
                    };
                    arrow.body = ArrowFunctionBody::FunctionBody(body);
                }
            }
            _ => {}
        }
        walk_mut::walk_property_definition(self, property);
    }
}
