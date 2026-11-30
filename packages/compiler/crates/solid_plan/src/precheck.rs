//! A syntactic pass that finds, before any analysis, the constructs [`build`](crate::build)
//! rejects whatever the facts say (JSX attribute values and the positions legacy reaches out of
//! source order, in every root, nested ones included), and what an output mode refuses on
//! syntax alone ([`Prechecked`]). A module that holds one costs a parse and this walk, not an
//! analysis.
//!
//! It only ever refuses what the builder refuses too (the builder checks everything again), so
//! a refusal changes no outcome, only how fast it comes. The errors it raises are syntactic: a
//! member tag that does not start with a value (`<class.v>`), which no mode can write as an
//! expression, an `import` or `export` outside the module top, which oxc parses but which is
//! not JavaScript ([`MODULE_DECLARATION_POSITION`]), and a component `ref` that is an optional
//! chain with no assignment ([`REF_OPTIONAL_TARGET`]). They are reported even where the module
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

/// The code of the compile error for a component `ref` whose value is an optional chain other
/// than `object?.property` (`ref={a?.[k]}`, `ref={a.b?.c}`, `ref={a?.b.c}`, `ref={a?.()}`):
/// no assignment exists for it, and Babel drops such a prop without a word. `ref={a?.b}` keeps
/// Babel's `!!a && (a.b = r$)`, and a native element applies any chain when it is callable.
/// Public surface.
pub const REF_OPTIONAL_TARGET: &str = "solid/ref-optional-target";

/// What the walk saw that an output mode may refuse on syntax alone: nothing today (the DOM's
/// boolean textarea value was the last).
#[derive(Debug, Default)]
pub struct Prechecked {}

/// Why the precheck stops a module.
#[derive(Debug)]
pub enum Rejected {
    /// The first construct the builder will refuse on syntax alone.
    Unsupported(Unsupported),
    /// A compile error: the first member tag that does not start with a value, module
    /// declaration outside the module top, or component ref with no assignment.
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
        let component = crate::is_component_tag(&element.opening_element.name);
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
                        if component
                            && self.error.is_none()
                            && matches!(&attribute.name, JSXAttributeName::Identifier(name) if name.name == "ref")
                            && unassignable_chain(expression)
                        {
                            self.error = Some(Diagnostic::error(
                                REF_OPTIONAL_TARGET,
                                oxc_span::GetSpan::span(expression),
                                "A component ref cannot be an optional chain other than `object?.property`: \
                                 nothing can be assigned to it",
                            ));
                        }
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

/// Whether a component ref's value, through `!`, `as` and `satisfies`, is an optional chain
/// other than `identifier?.property` ([`crate::guarded_ref_member`]).
fn unassignable_chain(mut expression: &Expression<'_>) -> bool {
    loop {
        expression = match expression {
            Expression::TSNonNullExpression(inner) => &inner.expression,
            Expression::TSAsExpression(inner) => &inner.expression,
            Expression::TSSatisfiesExpression(inner) => &inner.expression,
            Expression::ChainExpression(chain) => {
                return crate::guarded_ref_member(chain).is_none();
            }
            _ => return false,
        };
    }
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
