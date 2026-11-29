//! Babel's `transformCondition` on a value the plan describes as a [`Condition`]: each test
//! memoized inline (`memo(() => test)()`), or the outermost one hoisted into a named memo.

use oxc_allocator::{CloneIn, GetAllocator, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_span::Span;
use solid_plan::Condition;

use crate::build::{call_expression, identifier, thunk_of};

/// The value with its tests memoized; `hoist` names the memo of the outermost test, whose test
/// is handed back in `hoisted` (its call is `hoist()`).
pub(crate) fn hoisted_condition_value<'a, 'n>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    condition: &Condition,
    hoist: Option<&'n str>,
    memo: Option<&str>,
    hoisted: &mut Option<(&'n str, Expression<'a>)>,
) -> Expression<'a> {
    match (condition, value) {
        (
            Condition::Ternary {
                booleanize,
                consequent,
                alternate,
            },
            Expression::ConditionalExpression(conditional),
        ) => {
            let conditional = conditional.unbox();
            let test = if *booleanize {
                not_not(ast, span, conditional.test)
            } else {
                conditional.test
            };
            let test = test_call(ast, span, test, hoist, memo, hoisted);
            let consequent = branch(ast, span, conditional.consequent, consequent, memo);
            let alternate = branch(ast, span, conditional.alternate, alternate, memo);
            Expression::new_conditional_expression(span, test, consequent, alternate, ast)
        }
        (Condition::Chain(inner), Expression::LogicalExpression(logical)) => {
            let logical = logical.unbox();
            let left =
                hoisted_condition_value(ast, span, logical.left, inner, hoist, memo, hoisted);
            Expression::new_logical_expression(span, left, logical.operator, logical.right, ast)
        }
        (Condition::And { bool_left }, Expression::LogicalExpression(logical)) => {
            let logical = logical.unbox();
            if *bool_left {
                let test = test_call(ast, span, logical.left, hoist, memo, hoisted);
                Expression::new_logical_expression(
                    span,
                    test,
                    LogicalOperator::And,
                    logical.right,
                    ast,
                )
            } else {
                let left = logical.left.clone_in_with_semantic_ids(ast.allocator());
                let test = test_call(
                    ast,
                    span,
                    not_not(ast, span, logical.left),
                    hoist,
                    memo,
                    hoisted,
                );
                Expression::new_conditional_expression(span, test, logical.right, left, ast)
            }
        }
        (Condition::Unchanged, value) => value,
        (condition, value) => {
            unreachable!("condition {condition:?} planned for another shape: {value:?}")
        }
    }
}

/// The value with every test memoized inline.
pub(crate) fn condition_value<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    condition: &Condition,
    memo: Option<&str>,
) -> Expression<'a> {
    hoisted_condition_value(ast, span, value, condition, None, memo, &mut None)
}

/// A branch that is itself a condition is transformed inline.
fn branch<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    condition: &Option<Box<Condition>>,
    memo: Option<&str>,
) -> Expression<'a> {
    match condition {
        Some(condition) => condition_value(ast, span, value, condition, memo),
        None => value,
    }
}

/// The memoized test: `_c$()` for the outermost one (its memo hoisted), `memo(() => test)()`
/// inline.
fn test_call<'a, 'n>(
    ast: &AstBuilder<'a>,
    span: Span,
    test: Expression<'a>,
    hoist: Option<&'n str>,
    memo: Option<&str>,
    hoisted: &mut Option<(&'n str, Expression<'a>)>,
) -> Expression<'a> {
    let callee = match hoist {
        Some(name) => {
            *hoisted = Some((name, test));
            identifier(ast, span, name)
        }
        None => memo_thunk(ast, span, test, memo),
    };
    call_expression(ast, span, callee, ArenaVec::new_in(ast))
}

/// `memo(() => { return value; })`, or the bare thunk when `memoWrapper` is off.
pub(crate) fn memo_thunk<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    memo: Option<&str>,
) -> Expression<'a> {
    let thunk = thunk_of(ast, span, value);
    match memo {
        Some(memo) => call_expression(
            ast,
            span,
            identifier(ast, span, memo),
            ArenaVec::from_value_in(Argument::from(thunk), ast),
        ),
        None => thunk,
    }
}

pub(crate) fn not_not<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
) -> Expression<'a> {
    let inner = Expression::new_unary_expression(span, UnaryOperator::LogicalNot, value, ast);
    Expression::new_unary_expression(span, UnaryOperator::LogicalNot, inner, ast)
}
