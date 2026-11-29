//! Builds the plans of a module's JSX roots.
//!
//! Implemented: native elements whose content is known at compile time. Their attributes are
//! valueless, strings, or expressions that fold (literals and bindings with a known value);
//! their children are text, expressions that fold to a string or number, and elements of the
//! same kind. Everything else (components, fragments, dynamic expressions, spreads, nested
//! roots, positions the legacy transform reaches out of source order) is [`Unsupported`].

use std::cell::Cell;

use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
use solid_semantic::static_value::{Resolve, StaticValue, static_jsx_expression};
use solid_semantic::{Facts, StaticValues, Visible};
use solid_syntax::Module;

use crate::confident::{ConfidentValue, evaluate_confident};
use crate::text::{decode_jsx_attribute_entities, trim_jsx_text};
use crate::{
    AttrSlot, ChildrenSource, Confident, Element, ElementFlags, InlineValue, Insert, InsertKind,
    PlanExpr, PlanNode, PlanOptions, Plans, Root, RootKey, RootSite, Unsupported,
};

/// The plans of every JSX root of `module`, or the first construct outside what is implemented.
/// Reads `Facts::static_values`.
pub fn build(
    module: &Module<'_>,
    facts: &Facts,
    _options: &PlanOptions,
) -> Result<Plans, Unsupported> {
    let mut builder = Builder {
        values: facts.static_values(),
        sites: FxHashMap::default(),
        plans: Plans::default(),
        error: None,
    };
    builder.visit_program(&module.program);
    match builder.error {
        Some(error) => Err(error),
        None => Ok(builder.plans),
    }
}

struct Builder<'f> {
    values: &'f StaticValues,
    /// Roots in statement positions, found before their statement is walked.
    sites: FxHashMap<NodeId, RootSite>,
    plans: Plans,
    error: Option<Unsupported>,
}

impl Builder<'_> {
    fn fail(&mut self, error: Unsupported) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    /// Marks the roots of a statement that the transform lowers with their setup hoisted.
    fn note_statement_sites(&mut self, statement: &Statement<'_>) {
        let declaration = match statement {
            Statement::VariableDeclaration(declaration) => Some(declaration),
            Statement::ExportDeclaration(export) => match &export.declaration {
                Declaration::VariableDeclaration(declaration) => Some(declaration),
                _ => None,
            },
            Statement::ReturnStatement(statement) => {
                if let Some(Expression::JSXElement(element)) = &statement.argument {
                    self.sites.insert(
                        element.node_id(),
                        RootSite::Return {
                            statement: statement.node_id(),
                        },
                    );
                }
                if let Some(Expression::JSXFragment(fragment)) = &statement.argument {
                    self.sites.insert(
                        fragment.node_id(),
                        RootSite::Return {
                            statement: statement.node_id(),
                        },
                    );
                }
                None
            }
            _ => None,
        };
        let Some(declaration) = declaration else {
            return;
        };
        // The transform takes this path when any initializer is JSX under TypeScript
        // wrappers; only the bare ones are lowered with hoisted setup.
        let any_jsx = declaration.declarations.iter().any(|declarator| {
            declarator.init.as_ref().is_some_and(|init| {
                matches!(
                    init.get_inner_expression(),
                    Expression::JSXElement(_) | Expression::JSXFragment(_)
                )
            })
        });
        if !any_jsx {
            return;
        }
        for (index, declarator) in declaration.declarations.iter().enumerate() {
            let node = match &declarator.init {
                Some(Expression::JSXElement(element)) => element.node_id(),
                Some(Expression::JSXFragment(fragment)) => fragment.node_id(),
                _ => continue,
            };
            self.sites.insert(
                node,
                RootSite::VarInit {
                    statement: declaration.node_id(),
                    declarator: index,
                },
            );
        }
    }

    fn root(&mut self, element: &JSXElement<'_>) {
        let site = self
            .sites
            .remove(&element.node_id())
            .unwrap_or(RootSite::Expression);
        match self.element(element) {
            Ok(node) => {
                let key = RootKey::Jsx(element.node_id());
                self.plans.top_level.push(key);
                self.plans.roots.insert(
                    key,
                    Root {
                        key,
                        span: element.span,
                        node: PlanNode::Element(node),
                        site,
                        this_capture: None,
                        nested: Vec::new(),
                    },
                );
            }
            Err(error) => self.fail(error),
        }
    }

    fn element(&self, element: &JSXElement<'_>) -> Result<Element, Unsupported> {
        let opening = &element.opening_element;
        let tag = native_tag(&opening.name)
            .ok_or_else(|| Unsupported::new(opening.name.span(), "component"))?;
        let mut flags = ElementFlags::default();
        let mut attrs = Vec::with_capacity(opening.attributes.len());
        let mut xmlns = None;
        for item in &opening.attributes {
            let JSXAttributeItem::Attribute(attribute) = item else {
                return Err(Unsupported::new(item.span(), "spread attribute"));
            };
            let name = match &attribute.name {
                JSXAttributeName::Identifier(name) => name.name.to_string(),
                JSXAttributeName::NamespacedName(name) => {
                    format!("{}:{}", name.namespace.name, name.name.name)
                }
            };
            if is_removed_attribute(&name) {
                return Err(Unsupported::new(attribute.span, "removed 1.x attribute"));
            }
            if name == "children" {
                return Err(Unsupported::new(attribute.span, "children attribute"));
            }
            if name == "xmlns" && xmlns.is_none() {
                xmlns = string_value(attribute.value.as_ref());
            }
            match name.as_str() {
                "is" => flags.custom_element = true,
                "loading" if matches!(tag.as_str(), "img" | "iframe") => flags.lazy_media = true,
                "href" if tag == "a" => flags.claim_target = true,
                "action" if tag == "form" => flags.claim_target = true,
                _ => {}
            }
            if let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
                && !matches!(
                    container.expression,
                    JSXExpression::StringLiteral(_) | JSXExpression::NumericLiteral(_)
                )
            {
                flags.expression_attrs = true;
            }
            // The internal hydration key is never output.
            if name == "_hk" {
                continue;
            }
            let value = match &attribute.value {
                None => InlineValue::Bare,
                Some(JSXAttributeValue::StringLiteral(literal)) => {
                    let text = literal
                        .value
                        .as_str()
                        .ok_or_else(|| Unsupported::new(literal.span, "lone surrogate"))?;
                    InlineValue::Text(decode_jsx_attribute_entities(text))
                }
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    let Some(expression) = container.expression.as_expression() else {
                        // Empty containers are dropped.
                        continue;
                    };
                    InlineValue::Folded(self.fold(expression)?)
                }
                Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => {
                    return Err(Unsupported::new(attribute.span, "JSX attribute value"));
                }
            };
            attrs.push(AttrSlot::Inline {
                name,
                value,
                span: attribute.span,
            });
        }
        if tag.contains('-') {
            flags.custom_element = true;
        }
        flags.has_jsx_children = !element.children.is_empty();
        let mut children = Vec::with_capacity(element.children.len());
        for child in &element.children {
            match child {
                JSXChild::Text(text) => {
                    let text = trim_jsx_text(&text.value);
                    if !text.is_empty() {
                        children.push(PlanNode::Text(text));
                    }
                }
                JSXChild::ExpressionContainer(container) => {
                    if matches!(container.expression, JSXExpression::EmptyExpression(_)) {
                        continue;
                    }
                    let lookup = Lookup::new(self.values);
                    let value = static_jsx_expression(&container.expression, &lookup);
                    lookup.check(container.span)?;
                    let value =
                        value.ok_or_else(|| Unsupported::new(container.span, "dynamic child"))?;
                    children.push(PlanNode::Insert(Insert {
                        value: PlanExpr::Folded(value),
                        kind: InsertKind::Static,
                    }));
                }
                JSXChild::Element(child) => children.push(PlanNode::Element(self.element(child)?)),
                JSXChild::Fragment(fragment) => {
                    return Err(Unsupported::new(fragment.span, "fragment child"));
                }
                JSXChild::Spread(spread) => {
                    return Err(Unsupported::new(spread.span, "spread child"));
                }
            }
        }
        Ok(Element {
            node: element.node_id(),
            span: element.span,
            tag,
            attrs,
            spread: None,
            children,
            children_source: ChildrenSource::Jsx,
            flags,
            xmlns,
        })
    }

    /// An attribute expression's compile-time value (Babel's `evaluateAndInline`).
    fn fold(&self, expression: &Expression<'_>) -> Result<Confident, Unsupported> {
        let span = expression.span();
        match expression {
            Expression::StringLiteral(literal) => literal
                .value
                .as_str()
                .map(|text| Confident::Str(text.to_owned()))
                .ok_or_else(|| Unsupported::new(span, "lone surrogate")),
            Expression::NumericLiteral(literal) => Ok(Confident::Num(literal.value)),
            Expression::BooleanLiteral(literal) => Ok(Confident::Bool(literal.value)),
            _ => {
                let lookup = Lookup::new(self.values);
                let value = evaluate_confident(expression, &lookup);
                lookup.check(span)?;
                match value {
                    Some(ConfidentValue::Str(text)) => Ok(Confident::Str(text)),
                    Some(ConfidentValue::Num(value)) => Ok(Confident::Num(value)),
                    Some(ConfidentValue::Bool(value)) => Ok(Confident::Bool(value)),
                    Some(ConfidentValue::Nullish | ConfidentValue::Object) | None => {
                        Err(Unsupported::new(span, "dynamic attribute"))
                    }
                }
            }
        }
    }
}

/// Identifiers answered from the static-values fact; a reference the fact cannot answer makes
/// the evaluation unsupported.
struct Lookup<'f> {
    values: &'f StaticValues,
    unknown: Cell<bool>,
}

impl<'f> Lookup<'f> {
    fn new(values: &'f StaticValues) -> Self {
        Self {
            values,
            unknown: Cell::new(false),
        }
    }

    fn visible(&self, identifier: &IdentifierReference<'_>) -> Option<&'f Visible> {
        match self.values.get(identifier.node_id()) {
            Some(Visible::Unknown) | None => {
                self.unknown.set(true);
                None
            }
            Some(visible) => Some(visible),
        }
    }

    fn check(&self, span: oxc_span::Span) -> Result<(), Unsupported> {
        if self.unknown.get() {
            Err(Unsupported::new(span, "binding the transform may not see"))
        } else {
            Ok(())
        }
    }
}

impl Resolve for Lookup<'_> {
    fn value(&self, identifier: &IdentifierReference<'_>) -> Option<StaticValue> {
        self.visible(identifier)?.value().cloned()
    }

    fn flag(&self, identifier: &IdentifierReference<'_>) -> Option<bool> {
        self.visible(identifier)?.flag()
    }
}

/// The tag of a native element, `None` for a component (a capitalized, `_` or `$` initial, a
/// member expression or `this`).
fn native_tag(name: &JSXElementName<'_>) -> Option<String> {
    match name {
        JSXElementName::Identifier(identifier) => Some(identifier.name.to_string()),
        JSXElementName::IdentifierReference(identifier) => {
            let first = identifier.name.chars().next()?;
            (!(first.is_ascii_uppercase() || first == '_' || first == '$'))
                .then(|| identifier.name.to_string())
        }
        JSXElementName::NamespacedName(name) => {
            Some(format!("{}:{}", name.namespace.name, name.name.name))
        }
        JSXElementName::MemberExpression(_) | JSXElementName::ThisExpression(_) => None,
    }
}

/// Solid 1.x attribute forms 2.0 removed; the transform rejects them on native elements.
fn is_removed_attribute(name: &str) -> bool {
    name == "classList"
        || name.split_once(':').is_some_and(|(namespace, _)| {
            matches!(namespace, "on" | "oncapture" | "attr" | "bool" | "use")
        })
}

/// A string attribute's raw value, or a string literal in a container.
fn string_value(value: Option<&JSXAttributeValue<'_>>) -> Option<String> {
    match value? {
        JSXAttributeValue::StringLiteral(literal) => literal.value.as_str().map(str::to_owned),
        JSXAttributeValue::ExpressionContainer(container) => match &container.expression {
            JSXExpression::StringLiteral(literal) => literal.value.as_str().map(str::to_owned),
            _ => None,
        },
        JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_) => None,
    }
}

/// Whether a subtree holds JSX.
fn contains_jsx(visit: impl FnOnce(&mut FindJsx)) -> bool {
    let mut find = FindJsx(false);
    visit(&mut find);
    find.0
}

struct FindJsx(bool);

impl<'a> Visit<'a> for FindJsx {
    fn visit_jsx_element(&mut self, _: &JSXElement<'a>) {
        self.0 = true;
    }
    fn visit_jsx_fragment(&mut self, _: &JSXFragment<'a>) {
        self.0 = true;
    }
}

impl<'a> Visit<'a> for Builder<'_> {
    fn visit_statements(&mut self, statements: &oxc_allocator::Vec<'a, Statement<'a>>) {
        for statement in statements {
            if self.error.is_some() {
                return;
            }
            self.note_statement_sites(statement);
            self.visit_statement(statement);
        }
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        // The transform lowers a class property's value on its own, and reaches JSX in its key
        // or decorators only after the class statement, out of source order.
        let elsewhere = contains_jsx(|find| {
            find.visit_property_key(&property.key);
            for decorator in &property.decorators {
                find.visit_decorator(decorator);
            }
        });
        if elsewhere {
            self.fail(Unsupported::new(
                property.span,
                "JSX in a class property key",
            ));
            return;
        }
        let Some(value) = &property.value else {
            return;
        };
        let site = match value {
            Expression::JSXElement(element) => Some((element.node_id(), false)),
            Expression::JSXFragment(fragment) => Some((fragment.node_id(), false)),
            Expression::ArrowFunctionExpression(arrow) if arrow.is_expression() => {
                match arrow.get_expression() {
                    Some(Expression::JSXElement(element)) => Some((element.node_id(), true)),
                    Some(Expression::JSXFragment(fragment)) => Some((fragment.node_id(), true)),
                    _ => None,
                }
                .or_else(|| {
                    // Any other expression body is lowered after the class statement.
                    if contains_jsx(|find| find.visit_arrow_function_expression(arrow)) {
                        self.fail(Unsupported::new(
                            arrow.span,
                            "JSX in a class property arrow",
                        ));
                    }
                    None
                })
                .inspect(|_| {
                    if contains_jsx(|find| find.visit_formal_parameters(&arrow.params)) {
                        self.fail(Unsupported::new(
                            arrow.span,
                            "JSX in a class property arrow",
                        ));
                    }
                })
            }
            _ => None,
        };
        if let Some((node, arrow)) = site {
            let property = property.node_id();
            self.sites.insert(
                node,
                if arrow {
                    RootSite::ArrowClassField { property }
                } else {
                    RootSite::ClassField { property }
                },
            );
        }
        self.visit_expression(value);
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        if self.error.is_none() {
            self.root(element);
        }
    }

    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        self.fail(Unsupported::new(fragment.span, "fragment"));
    }
}
