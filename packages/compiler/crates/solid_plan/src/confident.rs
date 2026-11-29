//! The confident evaluation of attribute values (Babel's `path.evaluate()` as `evaluateAndInline`
//! uses it): literals, bindings with a known value, template literals, arithmetic, `!`, `void`,
//! `typeof`, `?:`, `&&`, `||`, `??`, and object and array literals of confident values.

use oxc_ast::ast::*;
use solid_semantic::static_value::{Resolve, StaticValue, format_number};

/// A value an attribute expression evaluates to.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfidentValue {
    Str(String),
    Num(f64),
    Bool(bool),
    Nullish,
    /// An object or array of confident values.
    Object,
}

impl ConfidentValue {
    pub fn truthy(&self) -> bool {
        match self {
            ConfidentValue::Str(value) => !value.is_empty(),
            ConfidentValue::Num(value) => *value != 0.0 && !value.is_nan(),
            ConfidentValue::Bool(value) => *value,
            ConfidentValue::Nullish => false,
            ConfidentValue::Object => true,
        }
    }

    fn as_text(&self) -> Option<String> {
        match self {
            ConfidentValue::Str(value) => Some(value.clone()),
            ConfidentValue::Num(value) => Some(format_number(*value)),
            ConfidentValue::Bool(_) | ConfidentValue::Nullish | ConfidentValue::Object => None,
        }
    }
}

pub fn evaluate_confident(
    expression: &Expression<'_>,
    resolve: &impl Resolve,
) -> Option<ConfidentValue> {
    match expression {
        Expression::StringLiteral(value) => {
            Some(ConfidentValue::Str(value.value.as_str()?.to_owned()))
        }
        Expression::NumericLiteral(value) => Some(ConfidentValue::Num(value.value)),
        Expression::BooleanLiteral(value) => Some(ConfidentValue::Bool(value.value)),
        Expression::NullLiteral(_) => Some(ConfidentValue::Nullish),
        Expression::Identifier(identifier) => match identifier.name.as_str() {
            "undefined" => Some(ConfidentValue::Nullish),
            "NaN" => Some(ConfidentValue::Num(f64::NAN)),
            "Infinity" => Some(ConfidentValue::Num(f64::INFINITY)),
            _ => {
                if let Some(value) = resolve.value(identifier) {
                    return Some(match value {
                        StaticValue::String(value) => ConfidentValue::Str(value),
                        StaticValue::Number(value) => ConfidentValue::Num(value),
                    });
                }
                resolve.flag(identifier).map(ConfidentValue::Bool)
            }
        },
        Expression::TemplateLiteral(template) => {
            let mut result = String::new();
            let mut expressions = template.expressions.iter();
            for (index, quasi) in template.quasis.iter().enumerate() {
                result.push_str(match quasi.value.cooked {
                    Some(cooked) => cooked.as_str()?,
                    None => quasi.value.raw.as_str(),
                });
                if index < template.quasis.len() - 1 {
                    let value = evaluate_confident(expressions.next()?, resolve)?;
                    result.push_str(&value.as_text()?);
                }
            }
            Some(ConfidentValue::Str(result))
        }
        Expression::BinaryExpression(binary) => {
            let left = evaluate_confident(&binary.left, resolve)?;
            let right = evaluate_confident(&binary.right, resolve)?;
            match binary.operator {
                BinaryOperator::Addition => match (&left, &right) {
                    (ConfidentValue::Num(left), ConfidentValue::Num(right)) => {
                        Some(ConfidentValue::Num(left + right))
                    }
                    _ => {
                        let mut text = left.as_text()?;
                        text.push_str(&right.as_text()?);
                        Some(ConfidentValue::Str(text))
                    }
                },
                BinaryOperator::Subtraction
                | BinaryOperator::Multiplication
                | BinaryOperator::Division => {
                    let (ConfidentValue::Num(left), ConfidentValue::Num(right)) = (left, right)
                    else {
                        return None;
                    };
                    Some(ConfidentValue::Num(match binary.operator {
                        BinaryOperator::Subtraction => left - right,
                        BinaryOperator::Multiplication => left * right,
                        _ => left / right,
                    }))
                }
                _ => None,
            }
        }
        Expression::UnaryExpression(unary) => {
            let value = evaluate_confident(&unary.argument, resolve)?;
            match unary.operator {
                UnaryOperator::LogicalNot => Some(ConfidentValue::Bool(!value.truthy())),
                UnaryOperator::UnaryNegation => match value {
                    ConfidentValue::Num(value) => Some(ConfidentValue::Num(-value)),
                    _ => None,
                },
                UnaryOperator::Void => Some(ConfidentValue::Nullish),
                UnaryOperator::Typeof => Some(ConfidentValue::Str(
                    match (&unary.argument, value) {
                        // Nullish conflates null and undefined; the argument tells them apart.
                        (Expression::NullLiteral(_), _) => "object",
                        (_, ConfidentValue::Nullish) => "undefined",
                        (_, ConfidentValue::Str(_)) => "string",
                        (_, ConfidentValue::Num(_)) => "number",
                        (_, ConfidentValue::Bool(_)) => "boolean",
                        (_, ConfidentValue::Object) => "object",
                    }
                    .to_owned(),
                )),
                _ => None,
            }
        }
        Expression::ParenthesizedExpression(inner) => {
            evaluate_confident(&inner.expression, resolve)
        }
        Expression::ConditionalExpression(conditional) => {
            if evaluate_confident(&conditional.test, resolve)?.truthy() {
                evaluate_confident(&conditional.consequent, resolve)
            } else {
                evaluate_confident(&conditional.alternate, resolve)
            }
        }
        Expression::LogicalExpression(logical) => {
            let left = evaluate_confident(&logical.left, resolve)?;
            let take_right = match logical.operator {
                LogicalOperator::Or => !left.truthy(),
                LogicalOperator::And => left.truthy(),
                LogicalOperator::Coalesce => left == ConfidentValue::Nullish,
            };
            if take_right {
                evaluate_confident(&logical.right, resolve)
            } else {
                Some(left)
            }
        }
        Expression::ObjectExpression(object) => {
            for property in &object.properties {
                let ObjectPropertyKind::ObjectProperty(property) = property else {
                    return None;
                };
                if property.key.is_computed() {
                    evaluate_confident(property.key.as_expression()?, resolve)?;
                }
                evaluate_confident(&property.value, resolve)?;
            }
            Some(ConfidentValue::Object)
        }
        Expression::ArrayExpression(array) => {
            for element in &array.elements {
                evaluate_confident(element.as_expression()?, resolve)?;
            }
            Some(ConfidentValue::Object)
        }
        _ => None,
    }
}
