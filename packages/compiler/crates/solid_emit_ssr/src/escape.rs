//! Escaping a hole's value (Babel's SSR `escapeExpression`), a rewrite of the value as it is
//! built: literals stay or escape at compile time, the results of functions, template literals,
//! conditionals, `&&` and arrows called in place escape in place, and anything else is wrapped
//! in `_$escape(value)` (`_$escape(value, true)` in an attribute).
//!
//! It allocates no name and changes no function or statement, so the layout does not need it;
//! whether it wraps anything decides only the `escape` import, which prints in a fixed place
//! whenever it is requested.

use oxc_allocator::{TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_span::GetSpan;
use oxc_str::Str;

use oxc_syntax::node::NodeId;

use crate::build::identifier;

/// How a string literal the rewrite reaches is treated.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Literals {
    /// The hole itself: a literal stays as written (the caller inlines literals it knows).
    Top,
    /// A position whose value the runtime writes as is: escape it.
    Escape,
    /// Inside a function value in an attribute: `_$ssrAttribute` stringifies the function's
    /// source, so literals stay as written.
    Keep,
}

impl Literals {
    /// The mode for a branch of a conditional or the right side of `&&`.
    fn branch(self) -> Literals {
        match self {
            Literals::Keep => Literals::Keep,
            Literals::Top | Literals::Escape => Literals::Escape,
        }
    }
}

pub(crate) struct Escaper<'b, 'a> {
    pub(crate) ast: &'b AstBuilder<'a>,
    /// Whether a value was wrapped in `_$escape`.
    pub(crate) wrapped: bool,
    /// The native elements left as they are (roots of their own, lowered later: Babel's
    /// `wontEscape`), by node.
    pub(crate) wont_escape: Vec<NodeId>,
    /// The lowered `<Show>` elements that are not roots of their own: one left in a consequent
    /// stands for its children's fragment.
    pub(crate) shows: &'b rustc_hash::FxHashSet<NodeId>,
}

impl<'a> Escaper<'_, 'a> {
    /// `_$escape(value[, true])`, spanned like the value.
    pub(crate) fn call(&mut self, value: Expression<'a>, attribute: bool) -> Expression<'a> {
        self.wrapped = true;
        let span = value.span();
        let mut arguments = ArenaVec::with_capacity_in(2, self.ast);
        arguments.push(Argument::from(value));
        if attribute {
            arguments.push(Argument::from(Expression::new_boolean_literal(
                span, true, self.ast,
            )));
        }
        Expression::new_call_expression(
            span,
            identifier(self.ast, span, "_$escape"),
            None,
            arguments,
            false,
            self.ast,
        )
    }

    /// Escapes `value` in place.
    // Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
    #[allow(clippy::wildcard_enum_match_arm)]
    pub(crate) fn escape(
        &mut self,
        value: &mut Expression<'a>,
        attribute: bool,
        literals: Literals,
    ) {
        let branch = literals.branch();
        // A function's returns escape like branches, except for a function value in an
        // attribute, whose literals stay as written at every depth.
        let returns = match literals {
            Literals::Top if attribute => Literals::Keep,
            Literals::Top | Literals::Escape | Literals::Keep => branch,
        };
        let escape_literals = literals == Literals::Escape;
        // A literal with a lone surrogate has no text to escape at compile time: it escapes at
        // runtime (so do a template's static parts in an attribute), unless kept as written.
        let runtime_literal = match &*value {
            Expression::StringLiteral(literal) => {
                literals != Literals::Keep && literal.value.as_str().is_none()
            }
            Expression::TemplateLiteral(template) => {
                let escapes_quasis = if template.expressions.is_empty() {
                    literals != Literals::Keep
                } else {
                    attribute
                };
                escapes_quasis
                    && template.quasis.iter().any(|quasi| {
                        quasi
                            .value
                            .cooked
                            .is_some_and(|cooked| cooked.as_str().is_none())
                    })
            }
            _ => false,
        };
        let text = |text: &str| {
            if attribute {
                solid_html::escape_attribute(text)
            } else {
                solid_html::escape_text_value(text)
            }
        };
        match value {
            Expression::StringLiteral(literal) if !runtime_literal => {
                if escape_literals && let Some(raw) = literal.value.as_str() {
                    let escaped = text(raw);
                    *value = Expression::new_string_literal(
                        literal.span,
                        Str::from_str_in(&escaped, self.ast),
                        None,
                        self.ast,
                    );
                }
            }
            Expression::NumericLiteral(_) | Expression::UnaryExpression(_) => {}
            Expression::TemplateLiteral(template)
                if template.expressions.is_empty() && !runtime_literal =>
            {
                let quasi = &template.quasis[0].value;
                let raw = match quasi.cooked {
                    Some(cooked) => cooked.as_str(),
                    None => Some(quasi.raw.as_str()),
                };
                if escape_literals && let Some(raw) = raw {
                    let escaped = text(raw);
                    *value = Expression::new_string_literal(
                        template.span,
                        Str::from_str_in(&escaped, self.ast),
                        None,
                        self.ast,
                    );
                }
            }
            Expression::ArrowFunctionExpression(arrow) => self.arrow(arrow, attribute, returns),
            Expression::FunctionExpression(function) => {
                if let Some(body) = &mut function.body {
                    self.returns(&mut body.statements, attribute, returns);
                }
            }
            Expression::TemplateLiteral(template) if !runtime_literal => {
                // The static parts would leave a raw `"` in an attribute: escape them now.
                if attribute {
                    self.quasis(template);
                }
                for expression in template.expressions.iter_mut() {
                    self.escape(expression, attribute, literals);
                }
            }
            Expression::BinaryExpression(binary) => {
                self.escape(&mut binary.left, attribute, literals);
                self.escape(&mut binary.right, attribute, literals);
            }
            Expression::ConditionalExpression(conditional) => {
                self.escape(&mut conditional.consequent, attribute, branch);
                self.escape(&mut conditional.alternate, attribute, branch);
            }
            // `&&` keeps its short circuit; `||` and `??` escape the result whole.
            Expression::LogicalExpression(logical) if logical.operator == LogicalOperator::And => {
                self.escape(&mut logical.right, attribute, branch);
            }
            // A function called in place: its result is the value.
            Expression::CallExpression(call)
                if matches!(
                    call.callee,
                    Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)
                ) =>
            {
                match &mut call.callee {
                    Expression::ArrowFunctionExpression(arrow) => {
                        self.arrow(arrow, attribute, branch);
                    }
                    Expression::FunctionExpression(function) => {
                        if let Some(body) = &mut function.body {
                            self.returns(&mut body.statements, attribute, branch);
                        }
                    }
                    _ => unreachable!("matched above"),
                }
            }
            // A native element renders markup that is safe as it is; so does a fragment of one,
            // a lowered `<Show>`'s consequent among them.
            Expression::JSXElement(element) if self.shows.contains(&element.node_id()) => {
                if !self_escapes(&element.children) {
                    let inner = value.take_in(self.ast);
                    *value = self.call(inner, attribute);
                }
            }
            Expression::JSXElement(element)
                if !solid_plan::is_component_tag(&element.opening_element.name) =>
            {
                self.wont_escape.push(element.node_id());
            }
            Expression::JSXFragment(fragment) if self_escapes(&fragment.children) => {}
            _ => {
                let inner = value.take_in(self.ast);
                *value = self.call(inner, attribute);
            }
        }
    }

    fn arrow(
        &mut self,
        arrow: &mut ArrowFunctionExpression<'a>,
        attribute: bool,
        literals: Literals,
    ) {
        if let Some(expression) = arrow.get_expression_mut() {
            self.escape(expression, attribute, literals);
        } else if let ArrowFunctionBody::FunctionBody(body) = &mut arrow.body {
            self.returns(&mut body.statements, attribute, literals);
        }
    }

    /// Escapes the `return` arguments of a function body at any depth, without entering nested
    /// functions or classes.
    fn returns(
        &mut self,
        statements: &mut ArenaVec<'a, Statement<'a>>,
        attribute: bool,
        literals: Literals,
    ) {
        for statement in statements.iter_mut() {
            self.statement_returns(statement, attribute, literals);
        }
    }

    // Matches on oxc's `Statement` fall back for every other shape; the lint is for plan enums.
    #[allow(clippy::wildcard_enum_match_arm)]
    fn statement_returns(
        &mut self,
        statement: &mut Statement<'a>,
        attribute: bool,
        literals: Literals,
    ) {
        match statement {
            Statement::ReturnStatement(ret) => {
                if let Some(argument) = &mut ret.argument {
                    self.escape(argument, attribute, literals);
                }
            }
            Statement::BlockStatement(block) => self.returns(&mut block.body, attribute, literals),
            Statement::IfStatement(statement) => {
                self.statement_returns(&mut statement.consequent, attribute, literals);
                if let Some(alternate) = &mut statement.alternate {
                    self.statement_returns(alternate, attribute, literals);
                }
            }
            Statement::SwitchStatement(statement) => {
                for case in statement.cases.iter_mut() {
                    self.returns(&mut case.consequent, attribute, literals);
                }
            }
            Statement::TryStatement(statement) => {
                self.returns(&mut statement.block.body, attribute, literals);
                if let Some(handler) = &mut statement.handler {
                    self.returns(&mut handler.body.body, attribute, literals);
                }
                if let Some(finalizer) = &mut statement.finalizer {
                    self.returns(&mut finalizer.body, attribute, literals);
                }
            }
            Statement::ForStatement(statement) => {
                self.statement_returns(&mut statement.body, attribute, literals);
            }
            Statement::ForInStatement(statement) => {
                self.statement_returns(&mut statement.body, attribute, literals);
            }
            Statement::ForOfStatement(statement) => {
                self.statement_returns(&mut statement.body, attribute, literals);
            }
            Statement::WhileStatement(statement) => {
                self.statement_returns(&mut statement.body, attribute, literals);
            }
            Statement::DoWhileStatement(statement) => {
                self.statement_returns(&mut statement.body, attribute, literals);
            }
            Statement::LabeledStatement(statement) => {
                self.statement_returns(&mut statement.body, attribute, literals);
            }
            Statement::WithStatement(statement) => {
                self.statement_returns(&mut statement.body, attribute, literals);
            }
            _ => {}
        }
    }

    /// Escapes a template literal's static parts for an attribute (a part with a lone surrogate
    /// stays: the runtime escapes the whole value instead).
    fn quasis(&self, template: &mut TemplateLiteral<'a>) {
        for quasi in template.quasis.iter_mut() {
            let text = match quasi.value.cooked {
                Some(cooked) => cooked.as_str(),
                None => Some(quasi.value.raw.as_str()),
            };
            let Some(text) = text else {
                continue;
            };
            let escaped = solid_html::escape_attribute(text);
            if escaped == text {
                continue;
            }
            let raw = escaped
                .replace('\\', "\\\\")
                .replace('`', "\\`")
                .replace("${", "\\${");
            quasi.value.cooked = Some(Str::from_str_in(&escaped, self.ast).into());
            quasi.value.raw = Str::from_str_in(&raw, self.ast);
        }
    }
}

/// A fragment whose one significant child is a native element (Babel's SSR check): its value is
/// that element's markup, which escapes itself.
fn self_escapes(children: &[JSXChild<'_>]) -> bool {
    let mut only = None;
    for child in children {
        match child {
            JSXChild::Text(text) if solid_plan::text::trim_jsx_text(&text.value).is_empty() => {}
            JSXChild::ExpressionContainer(container)
                if matches!(container.expression, JSXExpression::EmptyExpression(_)) => {}
            JSXChild::Element(element) if only.is_none() => only = Some(element),
            JSXChild::Text(_)
            | JSXChild::ExpressionContainer(_)
            | JSXChild::Element(_)
            | JSXChild::Fragment(_)
            | JSXChild::Spread(_) => return false,
        }
    }
    only.is_some_and(|element| !solid_plan::is_component_tag(&element.opening_element.name))
}
