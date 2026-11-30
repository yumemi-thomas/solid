//! `<Show>` lowering (`lowerShow`): which `<Show>` elements legacy rewrites, before the JSX
//! transform, into the ternary they render (`shared/lower_show.rs`), where, and from what.
//!
//! `<Show when={w} fallback={f}>children</Show>` becomes `w ? <>children</> : f` (`void 0` for
//! a missing part), written where the element stands:
//!
//! - [`ShowForm::Container`]: a child of a native element or a fragment, as `{ternary}`;
//! - [`ShowForm::Fragment`]: the sole child of a component, as `<>{ternary}</>`;
//! - [`ShowForm::Expression`]: an expression outside any JSX expression container, as
//!   `<>{ternary}</>`.
//!
//! A callback child (`{u => <b>{u().name}</b>}`) lowers to its body, each `u()` read as `when`,
//! when legacy's `callback_lowerable` holds ([`ShowCallback`]).
//!
//! Anywhere else (inside an expression container or an attribute, a component's non-sole
//! child), and for a `<Show>` with a spread, another attribute, `keyed`, a `when` that is not an
//! expression, a child that could be a function, or a callback legacy does not lower, it stays
//! a component. The decisions are
//! syntactic plus the import a tag resolves to; the rewrite of inner elements never changes an
//! outer one's.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_syntax::node::NodeId;
use oxc_syntax::scope::ScopeFlags;
use oxc_syntax::symbol::SymbolId;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::{Dynamic, JsxFacts};

/// The runtime modules a `Show` import is lowered from, besides the configured one.
const SOLID_SOURCES: [&str; 2] = ["solid-js", "@solidjs/web"];

/// Where a lowered `<Show>` stands, which decides how its ternary is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowForm {
    Container,
    Fragment,
    Expression,
}

/// What a lowered `<Show>` renders when `when` holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowChildren {
    /// No significant child: `void 0`.
    Empty,
    /// Its children, in a fragment.
    Jsx,
    /// A callback child (`{u => <b>{u().name}</b>}`) legacy lowers to its body, each `u()` read
    /// as a copy of `when` ([`ShowFacts::callback`]).
    Callback,
}

/// What a lowered `<Show>`'s callback child becomes: its body, with the parameter's reads
/// replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShowCallback {
    /// The body, a JSX element or fragment: the ternary's consequent.
    pub body: NodeId,
    /// The child container's expression (the arrow, as written).
    pub container: NodeId,
    /// Each `u()` call, read as a copy of `when`.
    pub calls: Vec<NodeId>,
    /// Each bare read of the parameter, which becomes `() => { return when; }`.
    pub bare: Vec<NodeId>,
    /// Every bare read is the whole value of a component's prop (not `ref` or `children`, not
    /// on a lowered `<Show>`), where the arrow is a static prop as the identifier is.
    pub bare_props: bool,
    /// Every `u()` sits where its shape decides nothing: the object of a member, an argument,
    /// an operand of a binary operator, a template literal's expression, a component prop's
    /// whole value (not `ref` or `children`, not on a lowered `<Show>`).
    pub neutral: bool,
}

/// A `fallback` value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// An expression container's expression.
    Expression(NodeId),
    /// A JSX element or fragment written as the attribute value.
    Jsx(NodeId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShowLowering {
    pub form: ShowForm,
    /// The `when` expression.
    pub when: NodeId,
    pub fallback: Option<Fallback>,
    pub children: ShowChildren,
}

/// The `<Show>` elements legacy lowers, by element node.
#[derive(Debug, Default)]
pub struct ShowFacts {
    lowered: FxHashMap<NodeId, ShowLowering>,
    callbacks: FxHashMap<NodeId, ShowCallback>,
}

impl ShowFacts {
    pub fn get(&self, element: NodeId) -> Option<&ShowLowering> {
        self.lowered.get(&element)
    }

    /// The callback child of a lowered `<Show>`.
    pub fn callback(&self, element: NodeId) -> Option<&ShowCallback> {
        self.callbacks.get(&element)
    }

    /// The lowered callbacks, by their child container's expression (the arrow).
    pub fn callback_containers(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.callbacks.values().map(|callback| callback.container)
    }

    /// Each `u()` of a lowered callback, with the `when` it reads as.
    pub fn substitutions(&self) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
        self.callbacks.iter().flat_map(move |(show, callback)| {
            let when = self.lowered[show].when;
            callback.calls.iter().map(move |&call| (call, when))
        })
    }

    /// Each bare read of a lowered callback's parameter.
    pub fn bare_reads(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.callbacks
            .values()
            .flat_map(|callback| callback.bare.iter().copied())
    }

    pub fn is_empty(&self) -> bool {
        self.lowered.is_empty()
    }

    pub fn len(&self) -> usize {
        self.lowered.len()
    }
}

pub(crate) fn analyze(
    module: &solid_syntax::Module<'_>,
    spelled: bool,
    scoping: &Scoping,
    module_name: &str,
    built_ins: &[&str],
    static_marker: &str,
) -> ShowFacts {
    let program = &module.program;
    let imports = solid_imports(program, module_name);
    let mut collector = Collector {
        program,
        scoping,
        shows: imports
            .iter()
            .filter(|(_, name)| *name == "Show")
            .map(|(symbol, _)| *symbol)
            .collect(),
        imports,
        // An unbound `<Show>` is spelled in the source (`spelled`, or the tree holds generated
        // ones).
        builtin: built_ins.contains(&"Show") && spelled,
        reads: std::cell::OnceCell::new(),
        marker: module
            .has_marker(static_marker)
            .then_some((module, static_marker)),
        context: vec![Context::Statement],
        facts: ShowFacts::default(),
    };
    if !collector.shows.is_empty() || collector.builtin {
        collector.visit_program(program);
    }
    collector.facts
}

/// The value imports from the runtime: local symbol, imported name.
fn solid_imports<'a>(program: &Program<'a>, module_name: &str) -> Vec<(SymbolId, &'a str)> {
    let mut imports = Vec::new();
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
        if !SOLID_SOURCES.contains(&source) && source != module_name {
            continue;
        }
        for specifier in import.specifiers.iter().flatten() {
            if let ImportDeclarationSpecifier::ImportSpecifier(specifier) = specifier
                && !specifier.import_kind.is_type()
                && let Some(symbol) = specifier.local.symbol_id.get()
            {
                imports.push((symbol, specifier.imported.name().as_str()));
            }
        }
    }
    imports
}

/// The bindings a copy of `when` reads the same as the original: `const` signal and memo
/// getters, and `const` stores, never written.
#[derive(Default)]
struct Reads {
    accessors: FxHashSet<SymbolId>,
    stores: FxHashSet<SymbolId>,
}

impl Reads {
    fn collect(program: &Program<'_>, scoping: &Scoping, imports: &[(SymbolId, &str)]) -> Self {
        struct Find<'s, 'i> {
            scoping: &'s Scoping,
            imports: &'i [(SymbolId, &'i str)],
            reads: Reads,
        }
        impl<'a> Visit<'a> for Find<'_, '_> {
            fn visit_variable_declaration(&mut self, declaration: &VariableDeclaration<'a>) {
                if declaration.kind == VariableDeclarationKind::Const {
                    for declarator in &declaration.declarations {
                        self.declarator(declarator);
                    }
                }
                walk::walk_variable_declaration(self, declaration);
            }
        }
        impl Find<'_, '_> {
            fn declarator(&mut self, declarator: &VariableDeclarator<'_>) {
                let Some(Expression::CallExpression(call)) = declarator.init.as_ref().map(unwrap)
                else {
                    return;
                };
                let Expression::Identifier(callee) = &call.callee else {
                    return;
                };
                let Some(factory) = resolve(self.scoping, callee).and_then(|symbol| {
                    self.imports
                        .iter()
                        .find(|(import, _)| *import == symbol)
                        .map(|(_, name)| *name)
                }) else {
                    return;
                };
                let single = || match &declarator.id {
                    BindingPattern::BindingIdentifier(id) => id.symbol_id.get(),
                    _ => None,
                };
                let first = || match &declarator.id {
                    BindingPattern::ArrayPattern(array) => match array.elements.first() {
                        Some(Some(BindingPattern::BindingIdentifier(id))) => id.symbol_id.get(),
                        _ => None,
                    },
                    _ => None,
                };
                let (symbol, store) = match factory {
                    "createMemo" => (single(), false),
                    "createSignal" => (first(), false),
                    "createProjection" => (single(), true),
                    "createStore" | "createOptimisticStore" => (first(), true),
                    _ => (None, false),
                };
                if let Some(symbol) = symbol
                    && !self.scoping.symbol_is_mutated(symbol)
                {
                    if store {
                        self.reads.stores.insert(symbol);
                    } else {
                        self.reads.accessors.insert(symbol);
                    }
                }
            }
        }
        let mut find = Find {
            scoping,
            imports,
            reads: Reads::default(),
        };
        find.visit_program(program);
        find.reads
    }
}

fn resolve(scoping: &Scoping, identifier: &IdentifierReference<'_>) -> Option<SymbolId> {
    identifier
        .reference_id
        .get()
        .and_then(|reference| scoping.get_reference(reference).symbol_id())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    /// Directly inside a JSX expression container or attribute (no function between).
    JsxExpression,
    Statement,
}

struct Collector<'s, 'p> {
    program: &'s Program<'p>,
    scoping: &'s Scoping,
    shows: FxHashSet<SymbolId>,
    imports: Vec<(SymbolId, &'p str)>,
    /// `Show` is a built-in, so an unbound `<Show>` is the runtime's.
    builtin: bool,
    /// Collected when the first callback child is met.
    reads: std::cell::OnceCell<Reads>,
    /// The module and its static marker, when a comment reads it.
    marker: Option<(&'s solid_syntax::Module<'p>, &'s str)>,
    context: Vec<Context>,
    facts: ShowFacts,
}

/// Whitespace text with a line break, or an empty container.
fn is_insignificant(child: &JSXChild<'_>) -> bool {
    match child {
        JSXChild::Text(text) => {
            text.value.chars().all(char::is_whitespace) && text.value.contains('\n')
        }
        JSXChild::ExpressionContainer(container) => {
            matches!(container.expression, JSXExpression::EmptyExpression(_))
        }
        _ => false,
    }
}

fn is_intrinsic(name: &JSXElementName<'_>) -> bool {
    match name {
        JSXElementName::Identifier(identifier) => identifier
            .name
            .starts_with(|c: char| c.is_ascii_lowercase()),
        JSXElementName::NamespacedName(_) => true,
        _ => false,
    }
}

fn unwrap<'b, 'a>(mut expression: &'b Expression<'a>) -> &'b Expression<'a> {
    loop {
        expression = match expression {
            Expression::ParenthesizedExpression(inner) => &inner.expression,
            Expression::TSAsExpression(inner) => &inner.expression,
            Expression::TSSatisfiesExpression(inner) => &inner.expression,
            Expression::TSNonNullExpression(inner) => &inner.expression,
            _ => return expression,
        }
    }
}

/// An expression whose value can never be a function.
fn is_never_function(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::BigIntLiteral(_)
        | Expression::RegExpLiteral(_)
        | Expression::StringLiteral(_)
        | Expression::TemplateLiteral(_)
        | Expression::JSXElement(_)
        | Expression::JSXFragment(_)
        | Expression::BinaryExpression(_)
        | Expression::UnaryExpression(_)
        | Expression::UpdateExpression(_) => true,
        Expression::ParenthesizedExpression(inner) => is_never_function(&inner.expression),
        Expression::ConditionalExpression(conditional) => {
            is_never_function(&conditional.consequent) && is_never_function(&conditional.alternate)
        }
        Expression::LogicalExpression(logical) => {
            is_never_function(&logical.left) && is_never_function(&logical.right)
        }
        _ => false,
    }
}

impl Collector<'_, '_> {
    fn reads(&self) -> &Reads {
        self.reads
            .get_or_init(|| Reads::collect(self.program, self.scoping, &self.imports))
    }

    fn is_show(&self, element: &JSXElement<'_>) -> bool {
        let JSXElementName::IdentifierReference(identifier) = &element.opening_element.name else {
            return false;
        };
        let symbol = identifier
            .reference_id
            .get()
            .and_then(|reference| self.scoping.get_reference(reference).symbol_id());
        match symbol {
            Some(symbol) => self.shows.contains(&symbol),
            None => identifier.name == "Show" && self.builtin,
        }
    }

    /// Legacy's `ternary` checks: the parts, when the element lowers.
    fn parts(&mut self, element: &JSXElement<'_>, form: ShowForm) -> Option<ShowLowering> {
        if !self.is_show(element) {
            return None;
        }
        // A static marker before the element would mark the ternary, which would then read
        // `when` once: the component keeps reading it, as written.
        if self
            .marker
            .is_some_and(|(module, marker)| module.is_marked(element.span.start, marker))
        {
            return None;
        }
        let mut when = None;
        let mut fallback = None;
        for item in &element.opening_element.attributes {
            let JSXAttributeItem::Attribute(attribute) = item else {
                return None;
            };
            let JSXAttributeName::Identifier(name) = &attribute.name else {
                return None;
            };
            let value = match &attribute.value {
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    Some(container.expression.as_expression()?.node_id())
                }
                Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => None,
                _ => return None,
            };
            match name.name.as_str() {
                "when" => {
                    if when.is_some() {
                        return None;
                    }
                    // `when=<x />` has no expression to test.
                    when = Some(value);
                }
                "fallback" => {
                    if fallback.is_some() {
                        return None;
                    }
                    fallback = Some(match (&attribute.value, value) {
                        (_, Some(expression)) => Fallback::Expression(expression),
                        (Some(JSXAttributeValue::Element(element)), None) => {
                            Fallback::Jsx(element.node_id())
                        }
                        (Some(JSXAttributeValue::Fragment(fragment)), None) => {
                            Fallback::Jsx(fragment.node_id())
                        }
                        _ => return None,
                    });
                }
                _ => return None,
            }
        }
        let when = when??;
        let significant: Vec<&JSXChild<'_>> = element
            .children
            .iter()
            .filter(|child| !is_insignificant(child))
            .collect();
        let sole = match significant.as_slice() {
            [JSXChild::ExpressionContainer(container)] => {
                container.expression.as_expression().map(unwrap)
            }
            _ => None,
        };
        let mut callback = None;
        let children = match sole {
            Some(Expression::ArrowFunctionExpression(arrow)) => {
                let when_expression = attribute_expression(element, "when")?;
                callback = Some(self.callback(arrow, when_expression)?);
                ShowChildren::Callback
            }
            Some(Expression::FunctionExpression(_)) => return None,
            Some(expression) if !is_never_function(expression) => return None,
            _ => {
                let function_child = significant.iter().any(|child| {
                    matches!(child, JSXChild::ExpressionContainer(container)
                        if matches!(
                            container.expression.as_expression().map(unwrap),
                            Some(Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_))
                        ))
                });
                if function_child {
                    return None;
                }
                if significant.is_empty() {
                    ShowChildren::Empty
                } else {
                    ShowChildren::Jsx
                }
            }
        };
        if let Some(mut callback) = callback {
            callback.container = significant
                .iter()
                .find_map(|child| match child {
                    JSXChild::ExpressionContainer(container) => container
                        .expression
                        .as_expression()
                        .map(|value| value.node_id()),
                    _ => None,
                })
                .expect("the callback's container");
            self.facts.callbacks.insert(element.node_id(), callback);
        }
        Some(ShowLowering {
            form,
            when,
            fallback,
            children,
        })
    }

    /// Legacy's `callback_lowerable`: one plain identifier parameter, never written, read only
    /// as `u()` or as a value; a JSX body; a `when` read twice the same; no name `when` reads
    /// declared by the callback. `None` keeps the component.
    fn callback(
        &self,
        arrow: &ArrowFunctionExpression<'_>,
        when: &Expression<'_>,
    ) -> Option<ShowCallback> {
        if arrow.r#async || arrow.params.items.len() != 1 || arrow.params.rest.is_some() {
            return None;
        }
        let param = &arrow.params.items[0];
        let BindingPattern::BindingIdentifier(id) = &param.pattern else {
            return None;
        };
        if param.initializer.is_some() {
            return None;
        }
        let symbol = id.symbol_id.get()?;
        if self.scoping.symbol_is_mutated(symbol) {
            return None;
        }
        let body = match &arrow.body {
            ArrowFunctionBody::FunctionBody(_) => return None,
            body => unwrap(body.as_expression()?),
        };
        let body_start = oxc_span::GetSpan::span(body).start;
        let body = match body {
            Expression::JSXElement(element) => element.node_id(),
            Expression::JSXFragment(fragment) => fragment.node_id(),
            _ => return None,
        };
        if !self.is_plain_read(when) {
            return None;
        }
        let mut names = Names::default();
        names.visit_expression(when);
        let mut bindings = Bindings::default();
        bindings.visit_arrow_function_expression(arrow);
        if names.0.iter().any(|name| bindings.0.contains(name)) {
            return None;
        }
        let mut reads = ParamReads {
            scoping: self.scoping,
            symbol,
            lowered: &self.facts.lowered,
            calls: Vec::new(),
            bare: Vec::new(),
            bare_props: true,
            neutral: true,
            bad: false,
            parents: Vec::new(),
            prop_read: None,
            prop_call: None,
            components: Vec::new(),
        };
        reads.visit_arrow_function_expression(arrow);
        let found = reads.calls.len() + reads.bare.len();
        if reads.bad || found != self.scoping.get_resolved_reference_ids(symbol).len() {
            return None;
        }
        // The component is kept where lowering would change what the callback reads: a bare
        // read of the parameter anywhere but as a component prop's whole value (it would be
        // `() => when`, a new function each time), a `u()` whose shape decides something
        // unless `when` has that shape (a getter call), and a static marker before `when` or
        // the body (the ternary would track what the marker keeps static).
        let call_shaped = matches!(when, Expression::CallExpression(call)
            if call.arguments.is_empty() && matches!(call.callee, Expression::Identifier(_)));
        let marked = |start: u32| {
            self.marker
                .is_some_and(|(module, marker)| module.is_marked(start, marker))
        };
        if !reads.bare_props
            || !call_shaped && !reads.neutral
            || marked(oxc_span::GetSpan::span(when).start)
            || marked(body_start)
        {
            return None;
        }
        Some(ShowCallback {
            body,
            // Set by the caller, which knows the container.
            container: body,
            calls: reads.calls,
            bare: reads.bare,
            bare_props: reads.bare_props,
            neutral: reads.neutral,
        })
    }

    /// A member chain (or plain read) rooted at a store.
    fn store_rooted(&self, object: &Expression<'_>) -> bool {
        match unwrap(object) {
            Expression::Identifier(identifier) => resolve(self.scoping, identifier)
                .is_some_and(|symbol| self.reads().stores.contains(&symbol)),
            object @ (Expression::StaticMemberExpression(_)
            | Expression::ComputedMemberExpression(_)
            | Expression::ChainExpression(_)) => self.is_plain_read(object),
            _ => false,
        }
    }

    /// Whether reading an expression again gives the same value with nothing run in between.
    fn is_plain_read(&self, expression: &Expression<'_>) -> bool {
        match expression {
            Expression::Identifier(_)
            | Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BigIntLiteral(_)
            | Expression::StringLiteral(_) => true,
            Expression::TemplateLiteral(template) => template.expressions.is_empty(),
            Expression::ParenthesizedExpression(inner) => self.is_plain_read(&inner.expression),
            Expression::TSAsExpression(inner) => self.is_plain_read(&inner.expression),
            Expression::TSSatisfiesExpression(inner) => self.is_plain_read(&inner.expression),
            Expression::TSNonNullExpression(inner) => self.is_plain_read(&inner.expression),
            Expression::ChainExpression(chain) => match &chain.expression {
                ChainElement::StaticMemberExpression(member) => self.store_rooted(&member.object),
                ChainElement::ComputedMemberExpression(member) => {
                    self.store_rooted(&member.object) && self.is_plain_read(&member.expression)
                }
                _ => false,
            },
            Expression::StaticMemberExpression(member) => self.store_rooted(&member.object),
            Expression::ComputedMemberExpression(member) => {
                self.store_rooted(&member.object) && self.is_plain_read(&member.expression)
            }
            Expression::CallExpression(call) => {
                call.arguments.is_empty()
                    && !call.optional
                    && matches!(&call.callee, Expression::Identifier(callee)
                        if resolve(self.scoping, callee)
                            .is_some_and(|symbol| self.reads().accessors.contains(&symbol)))
            }
            Expression::UnaryExpression(unary) => {
                unary.operator != UnaryOperator::Delete && self.is_plain_read(&unary.argument)
            }
            Expression::BinaryExpression(binary) => {
                self.is_plain_read(&binary.left) && self.is_plain_read(&binary.right)
            }
            Expression::LogicalExpression(logical) => {
                self.is_plain_read(&logical.left) && self.is_plain_read(&logical.right)
            }
            Expression::ConditionalExpression(conditional) => {
                self.is_plain_read(&conditional.test)
                    && self.is_plain_read(&conditional.consequent)
                    && self.is_plain_read(&conditional.alternate)
            }
            _ => false,
        }
    }

    fn lower_children(&mut self, children: &[JSXChild<'_>], form: ShowForm) {
        for child in children {
            if let JSXChild::Element(element) = child
                && let Some(lowering) = self.parts(element, form)
            {
                self.facts.lowered.insert(element.node_id(), lowering);
            }
        }
    }
}

/// The expression of attribute `name`.
fn attribute_expression<'b, 'a>(
    element: &'b JSXElement<'a>,
    name: &str,
) -> Option<&'b Expression<'a>> {
    element.opening_element.attributes.iter().find_map(|item| {
        let JSXAttributeItem::Attribute(attribute) = item else {
            return None;
        };
        match (&attribute.name, &attribute.value) {
            (
                JSXAttributeName::Identifier(identifier),
                Some(JSXAttributeValue::ExpressionContainer(container)),
            ) if identifier.name == name => container.expression.as_expression(),
            _ => None,
        }
    })
}

/// Every name an expression reads.
#[derive(Default)]
struct Names<'a>(FxHashSet<&'a str>);

impl<'a> Visit<'a> for Names<'a> {
    fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
        self.0.insert(identifier.name.as_str());
    }
}

/// Every name a function declares.
#[derive(Default)]
struct Bindings<'a>(FxHashSet<&'a str>);

impl<'a> Visit<'a> for Bindings<'a> {
    fn visit_binding_identifier(&mut self, identifier: &BindingIdentifier<'a>) {
        self.0.insert(identifier.name.as_str());
    }
}

/// The parameter's reads (legacy's `RefCounter`): `u()` calls and bare reads in expression
/// position; any other (a shorthand property, an optional call) is bad. Notes whether each
/// `u()` sits where its shape decides nothing.
struct ParamReads<'s> {
    scoping: &'s Scoping,
    symbol: SymbolId,
    /// The `<Show>` elements lowered so far (every one inside the callback).
    lowered: &'s FxHashMap<NodeId, ShowLowering>,
    calls: Vec<NodeId>,
    bare: Vec<NodeId>,
    bare_props: bool,
    neutral: bool,
    bad: bool,
    /// Whether the expression being visited is in a neutral position, innermost last.
    parents: Vec<bool>,
    /// The expression that is a component prop's whole value, while it is visited.
    prop_read: Option<NodeId>,
    /// The `u()` call that is a component prop's whole value, while it is visited: a static prop
    /// or a getter as its copy of `when` classifies, whatever `when`'s shape.
    prop_call: Option<NodeId>,
    /// Whether each element being visited is a component, innermost last.
    components: Vec<bool>,
}

impl ParamReads<'_> {
    fn is_param(&self, expression: &Expression<'_>) -> bool {
        matches!(expression, Expression::Identifier(identifier)
            if resolve(self.scoping, identifier) == Some(self.symbol))
    }
}

impl<'a> Visit<'a> for ParamReads<'_> {
    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        if property.shorthand && self.is_param(&property.value) {
            self.bad = true;
        }
        walk::walk_object_property(self, property);
    }

    fn visit_chain_expression(&mut self, chain: &ChainExpression<'a>) {
        if let ChainElement::CallExpression(call) = &chain.expression
            && self.is_param(&call.callee)
        {
            self.bad = true;
        }
        // `u()?.x`: the call is the member's object.
        self.parents.push(true);
        walk::walk_chain_expression(self, chain);
        self.parents.pop();
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.components.push(
            !is_intrinsic(&element.opening_element.name)
                && !self.lowered.contains_key(&element.node_id()),
        );
        walk::walk_jsx_element(self, element);
        self.components.pop();
    }

    fn visit_jsx_attribute(&mut self, attribute: &JSXAttribute<'a>) {
        if self.components.last() == Some(&true)
            && let JSXAttributeName::Identifier(name) = &attribute.name
            && !matches!(name.name.as_str(), "ref" | "children")
            && let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
            && let Some(value) = container.expression.as_expression()
            && self.is_param(value)
        {
            self.prop_read = Some(value.node_id());
        }
        if self.components.last() == Some(&true)
            && let JSXAttributeName::Identifier(name) = &attribute.name
            && !matches!(name.name.as_str(), "ref" | "children")
            && let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
            && let Some(Expression::CallExpression(call)) = container.expression.as_expression()
            && call.arguments.is_empty()
            && !call.optional
            && self.is_param(&call.callee)
        {
            self.prop_call = Some(call.node_id());
        }
        walk::walk_jsx_attribute(self, attribute);
        self.prop_read = None;
        self.prop_call = None;
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        if self.is_param(expression) {
            if self.prop_read != Some(expression.node_id()) {
                self.bare_props = false;
            }
            self.bare.push(expression.node_id());
            return;
        }
        if let Expression::CallExpression(call) = expression
            && call.arguments.is_empty()
            && !call.optional
            && self.is_param(&call.callee)
        {
            // Legacy counts the callee as a read of its own.
            self.calls.push(call.node_id());
            if !self.parents.last().copied().unwrap_or(false)
                && self.prop_call != Some(call.node_id())
            {
                self.neutral = false;
            }
            return;
        }
        let neutral = matches!(
            expression,
            Expression::StaticMemberExpression(_)
                | Expression::ComputedMemberExpression(_)
                | Expression::CallExpression(_)
                | Expression::NewExpression(_)
                | Expression::BinaryExpression(_)
                | Expression::TemplateLiteral(_)
        );
        self.parents.push(neutral);
        walk::walk_expression(self, expression);
        self.parents.pop();
    }
}

impl<'a> Visit<'a> for Collector<'_, '_> {
    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.context.push(Context::Statement);
        walk::walk_jsx_element(self, element);
        self.context.pop();
        let significant = element
            .children
            .iter()
            .filter(|child| !is_insignificant(child))
            .count();
        let form = if is_intrinsic(&element.opening_element.name) {
            Some(ShowForm::Container)
        } else if significant == 1 {
            Some(ShowForm::Fragment)
        } else {
            None
        };
        if let Some(form) = form {
            self.lower_children(&element.children, form);
        }
    }

    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        self.context.push(Context::Statement);
        walk::walk_jsx_fragment(self, fragment);
        self.context.pop();
        self.lower_children(&fragment.children, ShowForm::Container);
    }

    fn visit_jsx_expression_container(&mut self, container: &JSXExpressionContainer<'a>) {
        self.context.push(Context::JsxExpression);
        walk::walk_jsx_expression_container(self, container);
        self.context.pop();
    }

    fn visit_jsx_attribute(&mut self, attribute: &JSXAttribute<'a>) {
        self.context.push(Context::JsxExpression);
        walk::walk_jsx_attribute(self, attribute);
        self.context.pop();
    }

    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        self.context.push(Context::Statement);
        walk::walk_function(self, function, flags);
        self.context.pop();
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        self.context.push(Context::Statement);
        walk::walk_arrow_function_expression(self, arrow);
        self.context.pop();
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        walk::walk_expression(self, expression);
        if self.context.last() == Some(&Context::JsxExpression) {
            return;
        }
        if let Expression::JSXElement(element) = expression
            && let Some(lowering) = self.parts(element, ShowForm::Expression)
        {
            self.facts.lowered.insert(element.node_id(), lowering);
        }
    }
}

/// How the nodes `lowerShow` produces for one `<Show>` classify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShowDynamics {
    /// The ternary.
    pub ternary: Dynamic,
    /// `<>children</>`, the consequent.
    pub body: Option<Dynamic>,
    /// `<>{ternary}</>`, around the ternary in the fragment and expression forms.
    pub wrapper: Option<Dynamic>,
    /// The consequent reads something reactive, tags checked (what decides the memo).
    pub consequent: bool,
}

/// The classification of a lowered `<Show>`'s generated nodes, from the facts of its parts:
/// what legacy answers about the nodes it built. `None` when a part is unclassified.
pub fn dynamics(
    jsx: &JsxFacts,
    element: &JSXElement<'_>,
    lowering: &ShowLowering,
) -> Option<ShowDynamics> {
    let mut with_tags = false;
    let mut without_tags = false;
    let mut add = |(with, without): (bool, bool)| {
        with_tags |= with;
        without_tags |= without;
    };
    add(contribution(jsx, attribute_expression(element, "when")?)?);
    if let Some(fallback) = lowering.fallback {
        add(match fallback {
            Fallback::Expression(_) => {
                contribution(jsx, attribute_expression(element, "fallback")?)?
            }
            // A nested element is opaque.
            Fallback::Jsx(_) => (true, false),
        });
    }
    let mut consequent = false;
    let body = match lowering.children {
        ShowChildren::Jsx => {
            // Asked about directly, a fragment with children is dynamic with tags checked;
            // without, its children decide (a nested element or fragment contributes nothing).
            let mut without = false;
            for child in &element.children {
                without |= match child {
                    JSXChild::ExpressionContainer(container) => {
                        jsx.get(container.node_id())?.without_tags
                    }
                    JSXChild::Spread(spread) => jsx.get(spread.node_id())?.without_tags,
                    JSXChild::Text(_) | JSXChild::Element(_) | JSXChild::Fragment(_) => false,
                };
            }
            // As the ternary's branch it is opaque.
            add((true, false));
            consequent = true;
            Some(Dynamic {
                with_tags: true,
                without_tags: without,
                marked: false,
                has_jsx: true,
                opens_marked: false,
            })
        }
        // A callback lowers to its body, an element or fragment: opaque as a branch.
        ShowChildren::Callback => {
            let node = match callback_body(element)? {
                CallbackBody::Element(body) => {
                    add((true, false));
                    body.node_id()
                }
                CallbackBody::Fragment(body) => {
                    add((!body.children.is_empty(), false));
                    body.node_id()
                }
            };
            consequent = jsx.get(node)?.with_tags;
            None
        }
        ShowChildren::Empty => None,
    };
    let ternary = Dynamic {
        with_tags,
        without_tags,
        marked: false,
        has_jsx: true,
        opens_marked: false,
    };
    let wrapper = (lowering.form != ShowForm::Container).then_some(Dynamic {
        with_tags: true,
        without_tags,
        marked: false,
        has_jsx: true,
        opens_marked: false,
    });
    Some(ShowDynamics {
        ternary,
        body,
        wrapper,
        consequent,
    })
}

/// A callback child's body.
#[derive(Clone, Copy)]
pub enum CallbackBody<'b, 'a> {
    Element(&'b JSXElement<'a>),
    Fragment(&'b JSXFragment<'a>),
}

/// The body of a `<Show>`'s callback child, through parentheses and TypeScript wrappers.
pub fn callback_body<'b, 'a>(element: &'b JSXElement<'a>) -> Option<CallbackBody<'b, 'a>> {
    let arrow = element.children.iter().find_map(|child| match child {
        JSXChild::ExpressionContainer(container) => {
            match container.expression.as_expression()?.without_parentheses() {
                Expression::ArrowFunctionExpression(arrow) => Some(arrow),
                expression => match unwrap(expression) {
                    Expression::ArrowFunctionExpression(arrow) => Some(arrow),
                    _ => None,
                },
            }
        }
        _ => None,
    })?;
    match unwrap(arrow.get_expression()?) {
        Expression::JSXElement(element) => Some(CallbackBody::Element(element)),
        Expression::JSXFragment(fragment) => Some(CallbackBody::Fragment(fragment)),
        _ => None,
    }
}

/// What an expression contributes to the classification of the node holding it: its own
/// answer, except that nested JSX is opaque and a member is dynamic even off a namespace
/// import (static only when asked about directly).
fn contribution(jsx: &JsxFacts, expression: &Expression<'_>) -> Option<(bool, bool)> {
    Some(match expression {
        Expression::JSXElement(_) => (true, false),
        Expression::JSXFragment(fragment) => (!fragment.children.is_empty(), false),
        Expression::StaticMemberExpression(_)
        | Expression::ComputedMemberExpression(_)
        | Expression::PrivateFieldExpression(_) => (true, true),
        _ => {
            let dynamic = jsx.get(expression.node_id())?;
            (dynamic.with_tags, dynamic.without_tags)
        }
    })
}
