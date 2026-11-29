//! Compile-time values of expressions: the string or number a JSX child or attribute folds to.
//!
//! This is the evaluation Babel's `path.evaluate()` performs on the shapes the JSX transform
//! relies on, as the legacy compiler approximates it (`shared/utils.rs`). Identifiers are
//! answered by a [`Resolve`], so the same evaluation serves the facts (which resolve a name
//! against the bindings collected so far) and the plan (which reads the facts).

use oxc_ast::ast::*;

/// A string or number an expression folds to.
#[derive(Clone, Debug, PartialEq)]
pub enum StaticValue {
    String(String),
    Number(f64),
}

impl StaticValue {
    /// The text the value contributes to markup: strings as they are, numbers as JavaScript's
    /// `String(number)` prints them.
    pub fn into_text(self) -> String {
        match self {
            StaticValue::String(value) => value,
            StaticValue::Number(value) => format_number(value),
        }
    }
}

/// How an identifier evaluates.
pub trait Resolve {
    /// The string or number the binding visible at `identifier` holds.
    fn value(&self, identifier: &IdentifierReference<'_>) -> Option<StaticValue>;
    /// The boolean the binding visible at `identifier` holds.
    fn flag(&self, identifier: &IdentifierReference<'_>) -> Option<bool>;
}

/// No bindings: only literals and the global number constants evaluate.
pub struct Unbound;

impl Resolve for Unbound {
    fn value(&self, _: &IdentifierReference<'_>) -> Option<StaticValue> {
        None
    }
    fn flag(&self, _: &IdentifierReference<'_>) -> Option<bool> {
        None
    }
}

/// The value of a JSX child or attribute container: a string or number only, so booleans,
/// `null` and `undefined` stay dynamic (Babel's `getStaticExpression`). A top-level `?:` does
/// not fold here; nested inside an operand it does.
pub fn static_jsx_expression(
    expression: &JSXExpression<'_>,
    resolve: &impl Resolve,
) -> Option<StaticValue> {
    match expression {
        JSXExpression::StringLiteral(value) => {
            Some(StaticValue::String(value.value.as_str()?.to_owned()))
        }
        JSXExpression::NumericLiteral(value) => Some(StaticValue::Number(value.value)),
        JSXExpression::Identifier(identifier) => static_identifier(identifier, resolve),
        JSXExpression::UnaryExpression(unary) => {
            static_unary(unary.operator, &unary.argument, resolve)
        }
        JSXExpression::TemplateLiteral(template) => static_template(template, resolve),
        JSXExpression::BinaryExpression(binary) => {
            static_binary(&binary.left, binary.operator, &binary.right, resolve)
        }
        _ => None,
    }
}

/// The value of an expression, as a binding initializer or a nested operand.
pub fn static_expression(
    expression: &Expression<'_>,
    resolve: &impl Resolve,
) -> Option<StaticValue> {
    match expression {
        Expression::StringLiteral(value) => {
            Some(StaticValue::String(value.value.as_str()?.to_owned()))
        }
        Expression::NumericLiteral(value) => Some(StaticValue::Number(value.value)),
        Expression::Identifier(identifier) => static_identifier(identifier, resolve),
        Expression::UnaryExpression(unary) => {
            static_unary(unary.operator, &unary.argument, resolve)
        }
        Expression::TemplateLiteral(template) => static_template(template, resolve),
        Expression::BinaryExpression(binary) => {
            static_binary(&binary.left, binary.operator, &binary.right, resolve)
        }
        Expression::ParenthesizedExpression(parenthesized) => {
            static_expression(&parenthesized.expression, resolve)
        }
        Expression::ConditionalExpression(conditional) => {
            if static_boolean(&conditional.test, resolve)? {
                static_expression(&conditional.consequent, resolve)
            } else {
                static_expression(&conditional.alternate, resolve)
            }
        }
        _ => None,
    }
}

fn static_identifier(
    identifier: &IdentifierReference<'_>,
    resolve: &impl Resolve,
) -> Option<StaticValue> {
    // `path.evaluate()` resolves the global number constants; `undefined` evaluates too, but
    // fails the string-or-number test.
    match identifier.name.as_str() {
        "NaN" => Some(StaticValue::Number(f64::NAN)),
        "Infinity" => Some(StaticValue::Number(f64::INFINITY)),
        _ => resolve.value(identifier),
    }
}

fn static_boolean(expression: &Expression<'_>, resolve: &impl Resolve) -> Option<bool> {
    match expression {
        Expression::BooleanLiteral(value) => Some(value.value),
        Expression::Identifier(identifier) => resolve.flag(identifier),
        Expression::ParenthesizedExpression(parenthesized) => {
            static_boolean(&parenthesized.expression, resolve)
        }
        Expression::UnaryExpression(unary) if unary.operator == UnaryOperator::LogicalNot => {
            static_boolean(&unary.argument, resolve).map(|value| !value)
        }
        _ => None,
    }
}

fn static_unary(
    operator: UnaryOperator,
    argument: &Expression<'_>,
    resolve: &impl Resolve,
) -> Option<StaticValue> {
    if operator == UnaryOperator::Typeof {
        return static_typeof(argument, resolve).map(|name| StaticValue::String(name.to_owned()));
    }
    match (operator, static_expression(argument, resolve)?) {
        (UnaryOperator::UnaryNegation, StaticValue::Number(value)) => {
            Some(StaticValue::Number(-value))
        }
        (UnaryOperator::UnaryPlus, StaticValue::Number(value)) => Some(StaticValue::Number(value)),
        _ => None,
    }
}

/// `typeof` of a value `path.evaluate()` is confident about, including the literal shapes that
/// are not static child values themselves (booleans, `null`).
fn static_typeof(argument: &Expression<'_>, resolve: &impl Resolve) -> Option<&'static str> {
    match argument {
        Expression::BooleanLiteral(_) => Some("boolean"),
        Expression::NullLiteral(_) => Some("object"),
        Expression::Identifier(identifier) if identifier.name == "undefined" => Some("undefined"),
        Expression::UnaryExpression(unary)
            if unary.operator == UnaryOperator::Void
                && matches!(unary.argument, Expression::NumericLiteral(_)) =>
        {
            Some("undefined")
        }
        _ => match static_expression(argument, resolve)? {
            StaticValue::String(_) => Some("string"),
            StaticValue::Number(_) => Some("number"),
        },
    }
}

fn static_template(template: &TemplateLiteral<'_>, resolve: &impl Resolve) -> Option<StaticValue> {
    let mut result = String::new();
    let mut expressions = template.expressions.iter();
    for (index, quasi) in template.quasis.iter().enumerate() {
        result.push_str(match quasi.value.cooked {
            Some(cooked) => cooked.as_str()?,
            None => quasi.value.raw.as_str(),
        });
        if index < template.quasis.len() - 1 {
            let value = static_expression(expressions.next()?, resolve)?;
            result.push_str(&value.into_text());
        }
    }
    Some(StaticValue::String(result))
}

fn static_binary(
    left: &Expression<'_>,
    operator: BinaryOperator,
    right: &Expression<'_>,
    resolve: &impl Resolve,
) -> Option<StaticValue> {
    let left = static_expression(left, resolve)?;
    let right = static_expression(right, resolve)?;
    match operator {
        BinaryOperator::Addition => match (left, right) {
            (StaticValue::Number(left), StaticValue::Number(right)) => {
                Some(StaticValue::Number(left + right))
            }
            (left, right) => {
                let mut text = left.into_text();
                text.push_str(&right.into_text());
                Some(StaticValue::String(text))
            }
        },
        BinaryOperator::Subtraction | BinaryOperator::Multiplication | BinaryOperator::Division => {
            let (StaticValue::Number(left), StaticValue::Number(right)) = (left, right) else {
                return None;
            };
            Some(StaticValue::Number(match operator {
                BinaryOperator::Subtraction => left - right,
                BinaryOperator::Multiplication => left * right,
                _ => left / right,
            }))
        }
        _ => None,
    }
}

/// JavaScript's `Number::toString` (ECMA-262 §6.1.6.1.20): the shortest digits that round-trip,
/// in plain decimal when the exponent is in `-7 < e < 21` and in exponent form otherwise.
pub fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value == 0.0 {
        // -0 prints as "0".
        return "0".to_owned();
    }
    if value < 0.0 {
        return format!("-{}", format_number(-value));
    }
    if value.is_infinite() {
        return "Infinity".to_owned();
    }
    // `{:e}` gives `d[.ddd]e[-]x` with the shortest round-trip digits.
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific
        .split_once('e')
        .expect("LowerExp output has an exponent");
    let exponent: i32 = exponent.parse().expect("LowerExp exponent is an integer");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    // The value is `0.<digits> * 10^n`.
    let n = exponent + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        let (integer, fraction) = digits.split_at(n as usize);
        format!("{integer}.{fraction}")
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let sign = if exponent < 0 { '-' } else { '+' };
        let (first, rest) = digits.split_at(1);
        if rest.is_empty() {
            format!("{first}e{sign}{}", exponent.abs())
        } else {
            format!("{first}.{rest}e{sign}{}", exponent.abs())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::format_number;

    #[test]
    fn numbers_print_like_javascript() {
        for (value, text) in [
            (1.0, "1"),
            (-0.0, "0"),
            (0.5, "0.5"),
            (1e21, "1e+21"),
            (123456789012345680000.0, "123456789012345680000"),
            (1.5e-7, "1.5e-7"),
            (0.000001, "0.000001"),
            (f64::NAN, "NaN"),
            (f64::NEG_INFINITY, "-Infinity"),
        ] {
            assert_eq!(format_number(value), text);
        }
    }
}
