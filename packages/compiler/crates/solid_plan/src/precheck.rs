//! A syntactic pass that finds, before any analysis, the constructs [`build`](crate::build)
//! rejects whatever the facts say (JSX attribute values and the positions legacy reaches out of
//! source order, in every root, nested ones included), and what an output mode refuses on
//! syntax alone ([`Prechecked`]). A module that holds one costs a parse and this walk, not an
//! analysis.
//!
//! It only ever refuses what the builder refuses too (the builder checks everything again), so
//! a refusal changes no outcome, only how fast it comes. The errors it raises are syntactic: a
//! member tag that does not start with a value (`<class.v>`), which no mode can write as an
//! expression, and an `import` or `export` outside the module top, which oxc parses but which is
//! not JavaScript ([`MODULE_DECLARATION_POSITION`]). They are reported even where the module
//! would be refused, so no fallback writes it; the builder never sees such a module.

use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use solid_kernel::Diagnostic;
use solid_syntax::Module;

use crate::{PlanOptions, Unsupported};

/// The code of the compile error for an `import` or `export` declaration in a block, a function
/// body, a label's or a branch's body: anywhere but the program's list or a TypeScript module
/// block's. Public surface.
pub const MODULE_DECLARATION_POSITION: &str = "solid/module-declaration-position";

/// What the walk saw that an output mode may refuse on syntax alone.
#[derive(Debug, Default)]
pub struct Prechecked {
    /// The first native textarea without a spread whose default value (the first
    /// `defaultValue`, else the first `value`) is bare or a boolean as written: content the DOM
    /// moves out of its attributes as a hole.
    pub boolean_textarea: Option<oxc_span::Span>,
}

/// Why the precheck stops a module.
#[derive(Debug)]
pub enum Rejected {
    /// The first construct the builder will refuse on syntax alone.
    Unsupported(Unsupported),
    /// A compile error: the first member tag that does not start with a value, or module
    /// declaration outside the module top.
    Error(Diagnostic),
}

/// The first construct the builder will reject on syntax alone, or what the walk saw.
pub fn precheck(module: &Module<'_>, _options: &PlanOptions<'_>) -> Result<Prechecked, Rejected> {
    let mut check = Precheck {
        source: module.source(),
        lists: 0,
        module_block: false,
        module_item: false,
        found: None,
        error: None,
        seen: Prechecked::default(),
    };
    check.visit_program(&module.program);
    match (check.error, check.found) {
        (Some(error), _) => Err(Rejected::Error(error)),
        (None, Some(unsupported)) => Err(Rejected::Unsupported(unsupported)),
        (None, None) => Ok(check.seen),
    }
}

/// The compile error for the first member tag that does not start with a value (`<class.v>`),
/// for passes that print JSX without running [`precheck`] (refresh keeps JSX as written).
pub fn member_tag_error(module: &Module<'_>) -> Option<Diagnostic> {
    struct MemberTags<'s>(Precheck<'s>);
    impl<'a> Visit<'a> for MemberTags<'_> {
        fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
            if self.0.error.is_none() {
                self.0.member_tag(&element.opening_element.name);
                oxc_ast_visit::walk::walk_jsx_element(self, element);
            }
        }
    }
    let mut check = MemberTags(Precheck {
        source: module.source(),
        lists: 0,
        module_block: false,
        module_item: false,
        found: None,
        error: None,
        seen: Prechecked::default(),
    });
    check.visit_program(&module.program);
    check.0.error
}

struct Precheck<'s> {
    source: &'s str,
    /// How many statement lists the walk is inside.
    lists: u32,
    /// The next list walked is a TypeScript module block's.
    module_block: bool,
    /// The next statement walked is an item of the program's or a module block's list.
    module_item: bool,
    found: Option<Unsupported>,
    error: Option<Diagnostic>,
    seen: Prechecked,
}

impl Precheck<'_> {
    fn fail(&mut self, span: oxc_span::Span, reason: &'static str) {
        if self.found.is_none() {
            self.found = Some(Unsupported::new(span, reason));
        }
    }

    /// A member tag whose object is a reserved word or not an identifier (`<class.v>`,
    /// `<a-b.c>`): no output can read it as a value. Oxc rejects a dashed property itself.
    fn member_tag(&mut self, name: &JSXElementName<'_>) {
        let JSXElementName::MemberExpression(member) = name else {
            return;
        };
        let mut member: &JSXMemberExpression<'_> = member;
        let object = loop {
            match &member.object {
                JSXMemberExpressionObject::MemberExpression(inner) => member = inner,
                JSXMemberExpressionObject::IdentifierReference(object) => break object,
                JSXMemberExpressionObject::ThisExpression(_) => return,
            }
        };
        let name = object.name.as_str();
        let why = if oxc_syntax::keyword::is_reserved_keyword(name) {
            "is a reserved word"
        } else if !oxc_syntax::identifier::is_identifier_name(name) {
            "is not an identifier"
        } else {
            return;
        };
        let (line, column) = solid_kernel::location::line_column(self.source, object.span.start);
        self.error = Some(Diagnostic::error(
            "solid/parse",
            object.span,
            format!(
                "A JSX member tag must start with an identifier or `this`: `{name}` {why} ({line}:{})",
                column + 1
            ),
        ));
    }

    /// The structural checks of `Builder::element` and `Builder::component`. After a refusal,
    /// the walk goes on for the member tag error alone.
    fn element(&mut self, element: &JSXElement<'_>) {
        if self.error.is_some() {
            return;
        }
        self.member_tag(&element.opening_element.name);
        let attributes = &element.opening_element.attributes;
        if self.seen.boolean_textarea.is_none()
            && matches!(&element.opening_element.name,
                JSXElementName::Identifier(tag) if tag.name.eq_ignore_ascii_case("textarea"))
            && !attributes
                .iter()
                .any(|item| matches!(item, JSXAttributeItem::SpreadAttribute(_)))
            && boolean_textarea_value(attributes)
        {
            self.seen.boolean_textarea = Some(element.span);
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
                    // Wrapped before the precheck (`solid_syntax::normalize_jsx_attribute_values`); the
                    // builder refuses one that was not.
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
                    if let Some(expression) = container.expression.as_expression() {
                        self.expression(expression, container.span);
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

/// Whether a textarea's default value is bare or a boolean as written: the first
/// `defaultValue`, or the first `value` when there is no `defaultValue`.
fn boolean_textarea_value(attributes: &[JSXAttributeItem<'_>]) -> bool {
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
    let boolean = |attribute: Option<&JSXAttribute<'_>>| {
        attribute.is_some_and(|attribute| match &attribute.value {
            None => true,
            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                matches!(container.expression, JSXExpression::BooleanLiteral(_))
            }
            Some(
                JSXAttributeValue::StringLiteral(_)
                | JSXAttributeValue::Element(_)
                | JSXAttributeValue::Fragment(_),
            ) => false,
        })
    };
    let default = first("defaultValue");
    boolean(default) || (default.is_none() && boolean(first("value")))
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
        // The program's body is the first list walked; its items and a TypeScript module
        // block's are where imports and exports belong.
        self.lists += 1;
        let top = self.lists == 1 || std::mem::take(&mut self.module_block);
        for statement in statements {
            self.module_item = top;
            self.visit_statement(statement);
        }
        self.lists -= 1;
    }

    fn visit_statement(&mut self, statement: &Statement<'a>) {
        // An import or export anywhere else (another list, a label's or a branch's body) is a
        // compile error.
        if !std::mem::take(&mut self.module_item)
            && statement.is_module_declaration()
            && self.error.is_none()
        {
            self.error = Some(Diagnostic::error(
                MODULE_DECLARATION_POSITION,
                oxc_span::GetSpan::span(statement),
                "import and export declarations are only allowed at the top level of a module",
            ));
        }
        if self.error.is_none() {
            oxc_ast_visit::walk::walk_statement(self, statement);
        }
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.element(element);
    }

    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        if self.error.is_none() {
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
