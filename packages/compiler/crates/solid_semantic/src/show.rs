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
//! Anywhere else (inside an expression container or an attribute, a component's non-sole
//! child), and for a `<Show>` with a spread, another attribute, `keyed`, a `when` that is not an
//! expression, or a child that could be a function, it stays a component. The decisions are
//! syntactic plus the import a tag resolves to; the rewrite of inner elements never changes an
//! outer one's.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_syntax::node::NodeId;
use oxc_syntax::scope::ScopeFlags;
use oxc_syntax::symbol::SymbolId;
use rustc_hash::{FxHashMap, FxHashSet};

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
    /// A callback child (`{u => <b>{u().name}</b>}`), which legacy lowers to its body with `u()`
    /// read as `when` when `when` is a plain read: not modelled, so the rebuild refuses it.
    Callback,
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
}

impl ShowFacts {
    pub fn get(&self, element: NodeId) -> Option<&ShowLowering> {
        self.lowered.get(&element)
    }

    pub fn is_empty(&self) -> bool {
        self.lowered.is_empty()
    }

    pub fn len(&self) -> usize {
        self.lowered.len()
    }
}

pub(crate) fn analyze(
    program: &Program<'_>,
    source: &str,
    scoping: &Scoping,
    module_name: &str,
    built_ins: &[&str],
) -> ShowFacts {
    let mut collector = Collector {
        scoping,
        shows: show_imports(program, module_name),
        // An unbound `<Show>` is spelled in the source.
        builtin: built_ins.contains(&"Show") && source.contains("Show"),
        context: vec![Context::Statement],
        facts: ShowFacts::default(),
    };
    if !collector.shows.is_empty() || collector.builtin {
        collector.visit_program(program);
    }
    collector.facts
}

/// The locals of the value imports of `Show` from the runtime.
fn show_imports(program: &Program<'_>, module_name: &str) -> FxHashSet<SymbolId> {
    let mut shows = FxHashSet::default();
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
                && specifier.imported.name() == "Show"
                && let Some(symbol) = specifier.local.symbol_id.get()
            {
                shows.insert(symbol);
            }
        }
    }
    shows
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    /// Directly inside a JSX expression container or attribute (no function between).
    JsxExpression,
    Statement,
}

struct Collector<'s> {
    scoping: &'s Scoping,
    shows: FxHashSet<SymbolId>,
    /// `Show` is a built-in, so an unbound `<Show>` is the runtime's.
    builtin: bool,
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

impl Collector<'_> {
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
    fn parts(&self, element: &JSXElement<'_>, form: ShowForm) -> Option<ShowLowering> {
        if !self.is_show(element) {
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
        let children = match sole {
            Some(Expression::ArrowFunctionExpression(_)) => ShowChildren::Callback,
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
        Some(ShowLowering {
            form,
            when,
            fallback,
            children,
        })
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

impl<'a> Visit<'a> for Collector<'_> {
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
