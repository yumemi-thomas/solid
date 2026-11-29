//! A syntactic pass that finds, before any analysis, the constructs [`build`](crate::build)
//! rejects whatever the facts say: removed 1.x attributes, and `children` without a spread, on
//! native elements, JSX attribute values, the root's `this` (in an expression or a nested tag),
//! coverage pragmas, and the positions legacy reaches out of source order, in every root,
//! nested ones included. A module that holds one costs a parse and this walk, not an analysis.
//!
//! It only ever rejects what the builder rejects too (the builder checks everything again), so
//! it changes no outcome, only how fast the refusal comes.

use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use solid_syntax::Module;

use crate::component::{has_coverage_pragma, is_component_tag};
use crate::{PlanOptions, Unsupported};

/// The first construct the builder will reject on syntax alone.
pub fn precheck(module: &Module<'_>, _options: &PlanOptions<'_>) -> Result<(), Unsupported> {
    let mut check = Precheck {
        source: module.source(),
        found: None,
    };
    check.visit_program(&module.program);
    match check.found {
        Some(unsupported) => Err(unsupported),
        None => Ok(()),
    }
}

struct Precheck<'m> {
    source: &'m str,
    found: Option<Unsupported>,
}

impl Precheck<'_> {
    fn fail(&mut self, span: oxc_span::Span, reason: &'static str) {
        if self.found.is_none() {
            self.found = Some(Unsupported::new(span, reason));
        }
    }

    /// The structural checks of `Builder::element` and `Builder::component`.
    fn element(&mut self, element: &JSXElement<'_>, root: bool) {
        if self.found.is_some() {
            return;
        }
        let name = &element.opening_element.name;
        let component = is_component_tag(name);
        if component {
            self.tag(name, root);
        }
        let spread = element
            .opening_element
            .attributes
            .iter()
            .any(|item| matches!(item, JSXAttributeItem::SpreadAttribute(_)));
        if !component
            && !spread
            && matches!(&name, JSXElementName::Identifier(tag) if tag.name.eq_ignore_ascii_case("textarea"))
            && literal_textarea_value(&element.opening_element.attributes)
        {
            return self.fail(element.span, "textarea value");
        }
        for item in &element.opening_element.attributes {
            let attribute = match item {
                JSXAttributeItem::Attribute(attribute) => {
                    if !component {
                        let removed = match &attribute.name {
                            JSXAttributeName::Identifier(name) => {
                                if name.name == "children" && !spread {
                                    return self.fail(attribute.span, "children attribute");
                                }
                                name.name == "classList"
                            }
                            JSXAttributeName::NamespacedName(name) => matches!(
                                name.namespace.name.as_str(),
                                "on" | "oncapture" | "attr" | "bool" | "use"
                            ),
                        };
                        if removed {
                            return self.fail(attribute.span, "removed 1.x attribute");
                        }
                    }
                    attribute
                }
                JSXAttributeItem::SpreadAttribute(spread) => {
                    self.expression(&spread.argument, spread.span);
                    continue;
                }
            };
            match &attribute.value {
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    if let Some(expression) = container.expression.as_expression() {
                        self.expression(expression, container.span);
                    }
                }
                Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => {
                    self.fail(attribute.span, "JSX attribute value");
                }
                Some(JSXAttributeValue::StringLiteral(_)) | None => {}
            }
        }
        self.children(&element.children);
    }

    /// `Builder::callee`: the tags it refuses.
    fn tag(&mut self, name: &JSXElementName<'_>, root: bool) {
        match name {
            JSXElementName::MemberExpression(member) => {
                let mut member = member;
                loop {
                    match &member.object {
                        JSXMemberExpressionObject::MemberExpression(inner) => member = inner,
                        JSXMemberExpressionObject::ThisExpression(this) => {
                            if !root {
                                self.fail(this.span, "this in a root");
                            }
                            break;
                        }
                        JSXMemberExpressionObject::IdentifierReference(_) => break,
                    }
                }
            }
            JSXElementName::ThisExpression(this) => {
                if !root {
                    self.fail(this.span, "this in a root");
                }
            }
            JSXElementName::Identifier(_)
            | JSXElementName::IdentifierReference(_)
            | JSXElementName::NamespacedName(_) => {}
        }
    }

    fn children(&mut self, children: &[JSXChild<'_>]) {
        for child in children {
            match child {
                JSXChild::Element(child) => self.element(child, false),
                JSXChild::Fragment(fragment) => self.children(&fragment.children),
                JSXChild::ExpressionContainer(container) => {
                    match container.expression.as_expression() {
                        Some(expression) => self.expression(expression, container.span),
                        None => {
                            if has_coverage_pragma(self.source, container.span) {
                                self.fail(container.span, "coverage pragma");
                            }
                        }
                    }
                }
                JSXChild::Spread(spread) => self.expression(&spread.expression, spread.span),
                JSXChild::Text(_) => {}
            }
        }
    }

    /// `Builder::check_expression`: no `this` of the root's function; the roots nested in the
    /// expression are checked like any other.
    fn expression<'a>(&mut self, expression: &Expression<'a>, span: oxc_span::Span) {
        let mut find = Find::default();
        find.visit_expression(expression);
        if find.this {
            self.fail(span, "this in a root");
        } else if find.jsx {
            self.visit_expression(expression);
        }
    }
}

/// `Builder::element`'s textarea check, for values that are literals as written: the first
/// `defaultValue`, or the first `value` when there is no `defaultValue`.
fn literal_textarea_value(attributes: &[JSXAttributeItem<'_>]) -> bool {
    let first = |key: &str| {
        attributes.iter().find_map(|item| match item {
            JSXAttributeItem::Attribute(attribute) => matches!(
                &attribute.name,
                JSXAttributeName::Identifier(name) if name.name == key
            )
            .then_some(&**attribute),
            JSXAttributeItem::SpreadAttribute(_) => None,
        })
    };
    let literal = |attribute: Option<&JSXAttribute<'_>>| {
        attribute.is_some_and(|attribute| match &attribute.value {
            None | Some(JSXAttributeValue::StringLiteral(_)) => true,
            Some(JSXAttributeValue::ExpressionContainer(container)) => matches!(
                container.expression,
                JSXExpression::StringLiteral(_)
                    | JSXExpression::NumericLiteral(_)
                    | JSXExpression::BooleanLiteral(_)
            ),
            Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => false,
        })
    };
    let default = first("defaultValue");
    literal(default) || (default.is_none() && literal(first("value")))
}

#[derive(Default)]
struct Find {
    jsx: bool,
    this: bool,
    /// Inside a non-arrow function or class, where `this` is not the root's.
    nested_this_scope: u32,
}

impl<'a> Visit<'a> for Find {
    fn visit_jsx_element(&mut self, _: &JSXElement<'a>) {
        self.jsx = true;
    }
    fn visit_jsx_fragment(&mut self, _: &JSXFragment<'a>) {
        self.jsx = true;
    }
    fn visit_this_expression(&mut self, _: &ThisExpression) {
        if self.nested_this_scope == 0 {
            self.this = true;
        }
    }
    fn visit_function(&mut self, function: &Function<'a>, flags: oxc_syntax::scope::ScopeFlags) {
        self.nested_this_scope += 1;
        oxc_ast_visit::walk::walk_function(self, function, flags);
        self.nested_this_scope -= 1;
    }
    fn visit_class(&mut self, class: &Class<'a>) {
        self.nested_this_scope += 1;
        oxc_ast_visit::walk::walk_class(self, class);
        self.nested_this_scope -= 1;
    }
}

impl<'a> Visit<'a> for Precheck<'_> {
    fn visit_statement(&mut self, statement: &Statement<'a>) {
        if self.found.is_none() {
            oxc_ast_visit::walk::walk_statement(self, statement);
        }
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.element(element, true);
    }

    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        if self.found.is_none() {
            self.children(&fragment.children);
        }
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        let mut find = Find::default();
        find.visit_property_key(&property.key);
        for decorator in &property.decorators {
            find.visit_decorator(decorator);
        }
        if find.jsx {
            return self.fail(property.span, "JSX in a class property key");
        }
        if let Some(Expression::ArrowFunctionExpression(arrow)) = &property.value
            && arrow.is_expression()
            && !matches!(
                arrow.get_expression(),
                Some(Expression::JSXElement(_) | Expression::JSXFragment(_))
            )
        {
            let mut find = Find::default();
            find.visit_arrow_function_expression(arrow);
            if find.jsx {
                return self.fail(arrow.span, "JSX in a class property arrow");
            }
        }
        oxc_ast_visit::walk::walk_property_definition(self, property);
    }
}
