//! What a `broadcast(fn)` answer may read.
//!
//! A broadcast server function's outer body runs per caller (auth gates, redirects), but the
//! component or value it returns is computed once and shared by every caller with the same
//! arguments. Whatever the answer reads from the outer body is the first caller's, shown to
//! everyone. So the returned component (and any local function it reaches) and the returned
//! value may read only the parameters (the share key), their own locals and module scope.
//! A generator has no outer body (calling it runs nothing), so it is exempt.

use oxc_ast::{AstKind, ast::*};
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_span::{GetSpan, Span};
use oxc_syntax::{
    reference::ReferenceId,
    scope::{ScopeFlags, ScopeId},
    symbol::SymbolId,
};
use rustc_hash::{FxHashMap, FxHashSet};

const BROADCAST: &str = "broadcast";
/// `respond(value, init)`: only `value` is shared; each caller's response carries its `init`.
const RESPOND: &str = "respond";
/// Reads the calling request, which is the first caller's in a shared answer.
const GET_REQUEST_EVENT: &str = "getRequestEvent";
const WEB_SOURCE: &str = "@solidjs/web";

pub enum BroadcastError {
    /// `await` or `getRequestEvent()` written in a returned value; `what` completes "cannot".
    RequestRead { span: Span, what: &'static str },
    /// A returned value reads an outer-body binding declared at `declared_at`.
    AnswerRead {
        name: String,
        span: Span,
        declared_at: u32,
    },
    /// A returned component reads an outer-body binding declared at `declared_at`.
    RenderRead {
        name: String,
        span: Span,
        declared_at: u32,
    },
}

/// The local names `name` is imported as from one of `sources`.
fn imported<'s, 'a>(
    program: &'s Program<'a>,
    sources: impl Fn(&str) -> bool + 's,
    name: &'s str,
) -> impl Iterator<Item = &'s BindingIdentifier<'a>> + 's {
    program
        .body
        .iter()
        .filter_map(move |statement| match statement {
            Statement::ImportDeclaration(import)
                if import.source.value.as_str().is_some_and(&sources) =>
            {
                import.specifiers.as_ref()
            }
            _ => None,
        })
        .flatten()
        .filter_map(move |specifier| match specifier {
            ImportDeclarationSpecifier::ImportSpecifier(named) if named.imported.name() == name => {
                Some(&named.local)
            }
            _ => None,
        })
}

/// Whether the file imports the runtime's `broadcast` (and names it in its text).
pub(crate) fn applies(program: &Program<'_>, source: &str, sources: &[&str]) -> bool {
    source.contains(BROADCAST)
        && imported(program, |source| sources.contains(&source), BROADCAST)
            .next()
            .is_some()
}

pub(crate) fn validate(
    program: &Program<'_>,
    source: &str,
    scoping: &Scoping,
    sources: &[&str],
) -> Option<BroadcastError> {
    if !applies(program, source, sources) {
        return None;
    }
    let symbols = |name, from_web: bool| -> FxHashSet<SymbolId> {
        imported(
            program,
            move |source| (from_web && source == WEB_SOURCE) || sources.contains(&source),
            name,
        )
        .filter_map(|local| local.symbol_id.get())
        .collect()
    };
    let mut index = Index {
        declarations: FxHashMap::default(),
        reference_spans: vec![Span::default(); scoping.references_len()],
    };
    index.visit_program(program);
    let mut finder = Finder {
        scoping,
        index: &index,
        callees: symbols(BROADCAST, false),
        responders: symbols(RESPOND, true),
        request_reads: symbols(GET_REQUEST_EVENT, true),
        error: None,
    };
    finder.visit_program(program);
    finder.error
}

/// The node that first declares each function-like symbol, and every reference's span.
struct Index<'s, 'a> {
    declarations: FxHashMap<SymbolId, Declared<'s, 'a>>,
    reference_spans: Vec<Span>,
}

#[derive(Clone, Copy)]
enum Declared<'s, 'a> {
    Function(&'s Function<'a>),
    Declarator(&'s VariableDeclarator<'a>),
}

impl<'s, 'a> Index<'s, 'a> {
    fn declare(&mut self, symbol: Option<SymbolId>, declared: Declared<'s, 'a>) {
        if let Some(symbol) = symbol {
            self.declarations.entry(symbol).or_insert(declared);
        }
    }
}

impl<'a> Visit<'a> for Index<'a, 'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        match kind {
            AstKind::IdentifierReference(it) => {
                if let Some(reference) = it.reference_id.get() {
                    self.reference_spans[reference.index()] = it.span;
                }
            }
            AstKind::Function(function) => {
                let symbol = function.id.as_ref().and_then(|id| id.symbol_id.get());
                self.declare(symbol, Declared::Function(function));
            }
            AstKind::VariableDeclarator(declarator) => {
                for id in declarator.id.get_binding_identifiers() {
                    self.declare(id.symbol_id.get(), Declared::Declarator(declarator));
                }
            }
            _ => {}
        }
    }
}

struct Finder<'s, 'i, 'a> {
    scoping: &'s Scoping,
    index: &'i Index<'a, 'a>,
    callees: FxHashSet<SymbolId>,
    responders: FxHashSet<SymbolId>,
    request_reads: FxHashSet<SymbolId>,
    error: Option<BroadcastError>,
}

/// A function handed to `broadcast`: its scope, parameters and body.
struct Target<'b, 'a> {
    scope: ScopeId,
    /// A generator: calling it runs none of its body.
    generator: bool,
    params: &'b FormalParameters<'a>,
    body: Option<&'b FunctionBody<'a>>,
    /// An expression-bodied arrow's value.
    value: Option<&'b Expression<'a>>,
}

fn function_target<'b, 'a>(function: &'b Function<'a>) -> Option<Target<'b, 'a>> {
    Some(Target {
        scope: function.scope_id.get()?,
        generator: function.generator,
        params: &function.params,
        body: Some(function.body.as_deref()?),
        value: None,
    })
}

fn target_of<'b, 'a>(expression: &'b Expression<'a>) -> Option<Target<'b, 'a>> {
    match expression {
        Expression::ArrowFunctionExpression(arrow) => Some(Target {
            scope: arrow.scope_id.get()?,
            generator: false,
            params: &arrow.params,
            body: arrow.get_function_body(),
            value: arrow.get_expression(),
        }),
        Expression::FunctionExpression(function) => function_target(function),
        _ => None,
    }
}

impl<'i, 'a> Finder<'_, 'i, 'a> {
    /// The function a binding is declared as: `function f() {}` or `const f = () => {}`.
    fn declared_function(&self, symbol: SymbolId) -> Option<Target<'i, 'a>> {
        match self.index.declarations.get(&symbol)? {
            Declared::Function(function) => function_target(function),
            Declared::Declarator(declarator) => target_of(declarator.init.as_ref()?),
        }
    }

    /// A function written inline, or named by a binding declared as one.
    fn function_of<'b>(&self, expression: &'b Expression<'a>) -> Option<Target<'b, 'a>>
    where
        'i: 'b,
    {
        if let Expression::Identifier(identifier) = expression {
            return self
                .resolve(identifier)
                .and_then(|symbol| self.declared_function(symbol));
        }
        target_of(expression)
    }

    fn resolve(&self, identifier: &IdentifierReference<'_>) -> Option<SymbolId> {
        let reference = identifier.reference_id.get()?;
        self.scoping.get_reference(reference).symbol_id()
    }

    fn reference_span(&self, reference: ReferenceId) -> Span {
        self.index.reference_spans[reference.index()]
    }

    /// The shared part of a returned value: what `respond(value, init)` carries, else all of it.
    fn shared_part<'b>(&self, expression: &'b Expression<'a>) -> &'b Expression<'a> {
        if let Expression::CallExpression(call) = expression
            && let Expression::Identifier(callee) = &call.callee
            && self
                .resolve(callee)
                .is_some_and(|symbol| self.responders.contains(&symbol))
            && let Some(value) = call
                .arguments
                .first()
                .and_then(|argument| argument.as_expression())
        {
            return value;
        }
        expression
    }

    fn within(&self, scope: ScopeId, ancestor: ScopeId) -> bool {
        self.scoping
            .scope_ancestors(scope)
            .any(|scope| scope == ancestor)
    }

    fn check(&mut self, target: &Target<'_, 'a>) {
        if target.generator {
            return;
        }
        let scoping = self.scoping;
        let params: FxHashSet<SymbolId> = target
            .params
            .iter_bindings()
            .flat_map(|pattern| pattern.get_binding_identifiers())
            .filter_map(|binding| binding.symbol_id.get())
            // A reassigned parameter is no longer what the caller sent: not part of the key.
            .filter(|&symbol| {
                !scoping
                    .get_resolved_reference_ids(symbol)
                    .iter()
                    .any(|&reference| scoping.get_reference(reference).flags().is_write())
            })
            .collect();

        // The components the body returns, and the returned values that are not one.
        let mut queue: Vec<ScopeId> = Vec::new();
        let mut values: Vec<Span> = Vec::new();
        for expression in returned(target) {
            let expression = self.shared_part(expression);
            match self.function_of(expression) {
                Some(component) => {
                    if self.within(component.scope, target.scope) {
                        queue.push(component.scope);
                    }
                }
                None => {
                    let mut reads = RequestReads {
                        finder: self,
                        found: None,
                    };
                    reads.visit_expression(expression);
                    if let Some((span, what)) = reads.found {
                        self.error = Some(BroadcastError::RequestRead { span, what });
                        return;
                    }
                    values.push(expression.span());
                }
            }
        }

        // Outer-body bindings a returned value reads; a local function it calls is followed
        // as a component is.
        for symbol in scoping.symbol_ids() {
            let declared = scoping.symbol_scope_id(symbol);
            let declared_at = scoping.symbol_span(symbol).start;
            if !self.within(declared, target.scope)
                || params.contains(&symbol)
                || values
                    .iter()
                    .any(|value| value.start <= declared_at && declared_at < value.end)
            {
                continue;
            }
            for &reference_id in scoping.get_resolved_reference_ids(symbol) {
                if !scoping.get_reference(reference_id).flags().is_value() {
                    continue;
                }
                let span = self.reference_span(reference_id);
                if !values
                    .iter()
                    .any(|value| value.start <= span.start && span.end <= value.end)
                {
                    continue;
                }
                if let Some(function) = self.declared_function(symbol) {
                    queue.push(function.scope);
                    continue;
                }
                self.error = Some(BroadcastError::AnswerRead {
                    name: scoping.symbol_name(symbol).to_owned(),
                    span,
                    declared_at,
                });
                return;
            }
        }

        // Outer-body bindings a component (or a local function it reaches) reads.
        let mut seen = FxHashSet::default();
        while let Some(component) = queue.pop() {
            if !seen.insert(component) {
                continue;
            }
            for symbol in scoping.symbol_ids() {
                let declared = scoping.symbol_scope_id(symbol);
                if !self.within(declared, target.scope)
                    || self.within(declared, component)
                    || params.contains(&symbol)
                {
                    continue;
                }
                for &reference_id in scoping.get_resolved_reference_ids(symbol) {
                    let reference = scoping.get_reference(reference_id);
                    if !reference.flags().is_value()
                        || !self.within(reference.scope_id(), component)
                    {
                        continue;
                    }
                    if let Some(function) = self.declared_function(symbol) {
                        queue.push(function.scope);
                        continue;
                    }
                    self.error = Some(BroadcastError::RenderRead {
                        name: scoping.symbol_name(symbol).to_owned(),
                        span: self.reference_span(reference_id),
                        declared_at: scoping.symbol_span(symbol).start,
                    });
                    return;
                }
            }
        }
    }
}

/// `await` and `getRequestEvent()` in a returned value, not looking into nested functions
/// (they run when called, under whatever request calls them).
struct RequestReads<'f, 's, 'i, 'a> {
    finder: &'f Finder<'s, 'i, 'a>,
    found: Option<(Span, &'static str)>,
}

impl<'a> Visit<'a> for RequestReads<'_, '_, '_, 'a> {
    fn visit_await_expression(&mut self, expression: &AwaitExpression<'a>) {
        if self.found.is_none() {
            self.found = Some((expression.span, "await inside its returned expression"));
        }
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.found.is_some() {
            return;
        }
        if let Expression::Identifier(callee) = &call.callee
            && self
                .finder
                .resolve(callee)
                .is_some_and(|symbol| self.finder.request_reads.contains(&symbol))
        {
            self.found = Some((
                call.span,
                "read getRequestEvent() in its returned expression",
            ));
            return;
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_function(&mut self, _function: &Function<'a>, _flags: ScopeFlags) {}

    fn visit_arrow_function_expression(&mut self, _arrow: &ArrowFunctionExpression<'a>) {}
}

/// The values a function body returns, not looking into nested functions.
fn returned<'b, 'a>(target: &Target<'b, 'a>) -> Vec<&'b Expression<'a>> {
    let mut found = Vec::new();
    found.extend(target.value);
    for statement in target.body.iter().flat_map(|body| &body.statements) {
        returns_in(statement, &mut found);
    }
    found
}

fn returns_in<'b, 'a>(statement: &'b Statement<'a>, found: &mut Vec<&'b Expression<'a>>) {
    let all = |statements: &'b [Statement<'a>], found: &mut Vec<&'b Expression<'a>>| {
        for statement in statements {
            returns_in(statement, found);
        }
    };
    match statement {
        Statement::ReturnStatement(statement) => found.extend(statement.argument.as_ref()),
        Statement::BlockStatement(block) => all(&block.body, found),
        Statement::IfStatement(statement) => {
            returns_in(&statement.consequent, found);
            if let Some(alternate) = &statement.alternate {
                returns_in(alternate, found);
            }
        }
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
        _ => {}
    }
}

impl<'a> Visit<'a> for Finder<'_, '_, 'a> {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.error.is_some() {
            return;
        }
        let is_broadcast = matches!(&call.callee, Expression::Identifier(callee)
            if self.resolve(callee).is_some_and(|symbol| self.callees.contains(&symbol)));
        if is_broadcast
            && let Some(argument) = call
                .arguments
                .first()
                .and_then(|argument| argument.as_expression())
            && let Some(target) = self.function_of(argument)
        {
            self.check(&target);
        }
        if self.error.is_none() {
            walk::walk_call_expression(self, call);
        }
    }
}
