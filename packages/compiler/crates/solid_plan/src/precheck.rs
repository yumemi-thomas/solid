//! A syntactic pass that finds, before any analysis, the constructs [`build`](crate::build)
//! rejects whatever the facts say (JSX attribute values, coverage pragmas, and the positions
//! legacy reaches out of source order, in every root, nested ones included), and what an
//! output mode refuses on syntax alone ([`Prechecked`]). A module that holds one costs a parse and this walk, not an analysis.
//!
//! It only ever rejects what the builder rejects too (the builder checks everything again), so
//! it changes no outcome, only how fast the refusal comes.

use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use solid_syntax::Module;

use crate::component::has_coverage_pragma;
use crate::{PlanOptions, Unsupported};

/// What the walk saw that an output mode may refuse on syntax alone.
#[derive(Debug, Default)]
pub struct Prechecked {
    /// The first native textarea without a spread whose default value is a literal as written
    /// (the first `defaultValue`, else the first `value`): content the DOM moves out of its
    /// attributes.
    pub literal_textarea: Option<oxc_span::Span>,
}

/// The first construct the builder will reject on syntax alone, or what the walk saw.
pub fn precheck(
    module: &Module<'_>,
    _options: &PlanOptions<'_>,
) -> Result<Prechecked, Unsupported> {
    let mut check = Precheck {
        source: module.source(),
        lists: 0,
        module_block: false,
        found: None,
        seen: Prechecked::default(),
    };
    check.visit_program(&module.program);
    match check.found {
        Some(unsupported) => Err(unsupported),
        None => Ok(check.seen),
    }
}

struct Precheck<'m> {
    source: &'m str,
    /// How many statement lists the walk is inside.
    lists: u32,
    /// The next list walked is a TypeScript module block's.
    module_block: bool,
    found: Option<Unsupported>,
    seen: Prechecked,
}

impl Precheck<'_> {
    fn fail(&mut self, span: oxc_span::Span, reason: &'static str) {
        if self.found.is_none() {
            self.found = Some(Unsupported::new(span, reason));
        }
    }

    /// The structural checks of `Builder::element` and `Builder::component`.
    fn element(&mut self, element: &JSXElement<'_>) {
        if self.found.is_some() {
            return;
        }
        let attributes = &element.opening_element.attributes;
        if self.seen.literal_textarea.is_none()
            && matches!(&element.opening_element.name,
                JSXElementName::Identifier(tag) if tag.name.eq_ignore_ascii_case("textarea"))
            && !attributes
                .iter()
                .any(|item| matches!(item, JSXAttributeItem::SpreadAttribute(_)))
            && literal_textarea_value(attributes)
        {
            self.seen.literal_textarea = Some(element.span);
        }
        for item in &element.opening_element.attributes {
            let attribute = match item {
                JSXAttributeItem::Attribute(attribute) => attribute,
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

    fn children(&mut self, children: &[JSXChild<'_>]) {
        for child in children {
            match child {
                JSXChild::Element(child) => self.element(child),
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

    /// The roots nested in an expression are checked like any other.
    fn expression<'a>(&mut self, expression: &Expression<'a>, _span: oxc_span::Span) {
        let mut find = Find::default();
        find.visit_expression(expression);
        if find.jsx {
            self.visit_expression(expression);
        }
    }
}

/// Whether a textarea's default value is a literal as written: the first `defaultValue`, or
/// the first `value` when there is no `defaultValue`.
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
}

impl<'a> Visit<'a> for Find {
    fn visit_jsx_element(&mut self, _: &JSXElement<'a>) {
        self.jsx = true;
    }
    fn visit_jsx_fragment(&mut self, _: &JSXFragment<'a>) {
        self.jsx = true;
    }
}

impl<'a> Visit<'a> for Precheck<'_> {
    fn visit_ts_module_block(&mut self, block: &TSModuleBlock<'a>) {
        self.module_block = true;
        oxc_ast_visit::walk::walk_ts_module_block(self, block);
        self.module_block = false;
    }

    fn visit_statements(&mut self, statements: &oxc_allocator::Vec<'a, Statement<'a>>) {
        // The program's body is the first list walked; an import or export in any other but a
        // TypeScript module block's is refused.
        self.lists += 1;
        let module_block = std::mem::take(&mut self.module_block);
        if self.lists > 1
            && !module_block
            && let Some(statement) = statements
                .iter()
                .find(|statement| statement.is_module_declaration())
        {
            self.fail(
                oxc_span::GetSpan::span(statement),
                "module declaration outside the module top",
            );
        }
        oxc_ast_visit::walk::walk_statements(self, statements);
        self.lists -= 1;
    }

    fn visit_statement(&mut self, statement: &Statement<'a>) {
        if self.found.is_none() {
            oxc_ast_visit::walk::walk_statement(self, statement);
        }
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.element(element);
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
        oxc_ast_visit::walk::walk_property_definition(self, property);
    }
}
