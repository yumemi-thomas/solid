//! A syntactic pass that finds, before any analysis, the constructs [`build`](crate::build)
//! rejects whatever the facts say: components, fragments, spread attributes, JSX nested in an
//! expression, object attribute values, the root's `this`, and the positions legacy reaches out
//! of source order. A module that holds one costs a parse and this walk, not an analysis.
//!
//! It only ever rejects what the builder rejects too (the builder checks everything again), so
//! it changes no outcome, only how fast the refusal comes.

use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use solid_syntax::Module;

use crate::Unsupported;

/// The first construct the builder will reject on syntax alone.
pub fn precheck(module: &Module<'_>) -> Result<(), Unsupported> {
    let mut check = Precheck(None);
    check.visit_program(&module.program);
    match check.0 {
        Some(unsupported) => Err(unsupported),
        None => Ok(()),
    }
}

struct Precheck(Option<Unsupported>);

impl Precheck {
    fn fail(&mut self, span: oxc_span::Span, reason: &'static str) {
        if self.0.is_none() {
            self.0 = Some(Unsupported::new(span, reason));
        }
    }

    /// The structural checks of `Builder::element`.
    fn element(&mut self, element: &JSXElement<'_>) {
        if self.0.is_some() {
            return;
        }
        let name = &element.opening_element.name;
        let component = match name {
            JSXElementName::Identifier(_) | JSXElementName::NamespacedName(_) => false,
            JSXElementName::IdentifierReference(identifier) => identifier
                .name
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_uppercase() || first == '_' || first == '$'),
            JSXElementName::MemberExpression(_) | JSXElementName::ThisExpression(_) => true,
        };
        if component {
            return self.fail(name.span(), "component");
        }
        for item in &element.opening_element.attributes {
            let JSXAttributeItem::Attribute(attribute) = item else {
                return self.fail(item.span(), "spread attribute");
            };
            match &attribute.value {
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    if let Some(expression) = container.expression.as_expression() {
                        self.expression(expression, container.span);
                        if matches!(expression, Expression::ObjectExpression(_)) {
                            self.fail(expression.span(), "object attribute");
                        }
                    }
                }
                Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => {
                    self.fail(attribute.span, "JSX attribute value");
                }
                Some(JSXAttributeValue::StringLiteral(_)) | None => {}
            }
        }
        for child in &element.children {
            match child {
                JSXChild::Element(child) => self.element(child),
                JSXChild::Fragment(fragment) => self.fail(fragment.span, "fragment child"),
                JSXChild::ExpressionContainer(container) => {
                    if let Some(expression) = container.expression.as_expression() {
                        self.expression(expression, container.span);
                    }
                }
                JSXChild::Spread(spread) => self.expression(&spread.expression, spread.span),
                JSXChild::Text(_) => {}
            }
        }
    }

    /// `Builder::check_expression`: no nested root, no `this` of the root's function.
    fn expression(&mut self, expression: &Expression<'_>, span: oxc_span::Span) {
        let mut find = Find::default();
        find.visit_expression(expression);
        if find.jsx {
            self.fail(span, "nested root");
        } else if find.this {
            self.fail(span, "this in a root");
        }
    }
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

impl<'a> Visit<'a> for Precheck {
    fn visit_statement(&mut self, statement: &Statement<'a>) {
        if self.0.is_none() {
            oxc_ast_visit::walk::walk_statement(self, statement);
        }
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.element(element);
    }

    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        self.fail(fragment.span, "fragment");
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
