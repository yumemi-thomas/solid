//! Builds the nodes of a laid-out module: each root's value and the temps it assigns, and the
//! prelude legacy prepends (`prepend_helpers`).
//!
//! Every generated node carries the span legacy gives it, which places comments and source-map
//! segments.

use oxc_allocator::{TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::VisitMut;
use oxc_span::{GetSpan, SPAN, Span};
use oxc_str::{Ident, Str};
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
use solid_kernel::Imports;
use solid_plan::{Confident, ConfidentValue, ExprRef, Fold, ObjectKey, ObjectValue};

use crate::escape::{Escaper, Literals};
use crate::{
    Attribute, AttributeForm, Init, Layout, NodeLayout, RootLayout, TemplateLayout, Value,
    build_component, helper_rank,
};

/// A root's value, and the temps it assigns first (`name = init`), in order: declared before
/// its statement in a statement position, else assigned in a sequence before the value and
/// declared bare in the scope around it.
pub struct Built<'a> {
    pub value: Expression<'a>,
    pub temps: Vec<(&'a str, Expression<'a>)>,
    /// The temps of the templates lowered in place inside the root, declared bare in the scope
    /// around it (before the root's own, which a root in an expression declares there too).
    pub bare: Vec<&'a str>,
    /// The root's span, which the declarations and assignments carry.
    pub span: Span,
    /// When the root was lowered.
    pub order: usize,
}

impl<'a> Built<'a> {
    /// The value in an expression: `(a = init, …, value)`, its temps declared elsewhere.
    pub fn in_place(self, ast: &AstBuilder<'a>) -> Expression<'a> {
        sequence(ast, self.span, self.temps, self.value)
    }

    /// The temps as one `var a = init, …;` before the root's statement.
    pub fn declaration(&mut self, ast: &AstBuilder<'a>) -> Option<Statement<'a>> {
        if self.temps.is_empty() {
            return None;
        }
        let temps = std::mem::take(&mut self.temps);
        Some(var_declaration(
            ast,
            self.span,
            temps.into_iter().map(|(name, init)| (name, Some(init))),
        ))
    }
}

/// `(a = init, …, value)`, or the value alone without temps.
pub(crate) fn sequence<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    temps: Vec<(&'a str, Expression<'a>)>,
    value: Expression<'a>,
) -> Expression<'a> {
    if temps.is_empty() {
        return value;
    }
    let mut expressions = ArenaVec::with_capacity_in(temps.len() + 1, ast);
    for (name, init) in temps {
        let target = AssignmentTarget::AssignmentTargetIdentifier(IdentifierReference::boxed(
            span,
            Ident::from_str_in(name, ast),
            ast,
        ));
        expressions.push(Expression::new_assignment_expression(
            span,
            AssignmentOperator::Assign,
            target,
            init,
            ast,
        ));
    }
    expressions.push(value);
    Expression::new_sequence_expression(span, expressions, ast)
}

/// What building needs beside the layout: the module the helpers come from, the imports (for
/// `_$escape`, which escaping requests as it wraps), and the memo helper's local name.
pub struct Builder<'b, 'a> {
    pub ast: &'b AstBuilder<'a>,
    pub imports: &'b mut Imports,
    pub module_name: &'b str,
    /// `_$memo` (after the configured name); `None` when `memoWrapper` is off.
    pub memo: Option<&'b str>,
}

/// What building one root reads and writes.
pub(crate) struct Cx<'c, 'a> {
    pub(crate) ast: &'c AstBuilder<'a>,
    pub(crate) sources: Sources<'a>,
    pub(crate) escaper: Escaper<'c, 'a>,
    pub(crate) memo: Option<&'c str>,
}

/// Builds a laid-out root, moving its hole expressions out of `root` (its JSX).
pub fn build_node<'a>(
    builder: &mut Builder<'_, 'a>,
    layout: &RootLayout<'_>,
    root: &mut Expression<'a>,
) -> Built<'a> {
    let ast = builder.ast;
    let mut cx = Cx {
        ast,
        sources: Sources {
            expressions: take_sources(root, ast),
        },
        escaper: Escaper {
            ast,
            wrapped: false,
        },
        memo: builder.memo,
    };
    let (value, temps) = match &layout.node {
        NodeLayout::Template(template) => build_template(&mut cx, template),
        NodeLayout::Component(component) => {
            (build_component::component(&mut cx, component), Vec::new())
        }
        NodeLayout::Fragment(fragment) => {
            (build_component::fragment(&mut cx, fragment), Vec::new())
        }
    };
    if cx.escaper.wrapped {
        builder.imports.request(
            helper_rank("escape"),
            builder.module_name,
            "escape",
            "_$escape",
        );
    }
    Built {
        value,
        temps,
        bare: layout
            .bare
            .iter()
            .map(|name| Ident::from_str_in(name, ast).as_str())
            .collect(),
        span: root.span(),
        order: layout.order,
    }
}

/// A root's container expressions, moved out of its JSX, by node.
pub(crate) struct Sources<'a> {
    expressions: FxHashMap<NodeId, Expression<'a>>,
}

impl<'a> Sources<'a> {
    pub(crate) fn take(&mut self, value: ExprRef) -> Expression<'a> {
        self.expressions
            .remove(&value.0)
            .expect("every runtime value was taken from the root")
    }
}

/// Moves every expression of a root's containers, spread children and spread attributes out of
/// its JSX.
fn take_sources<'a>(
    root: &mut Expression<'a>,
    ast: &AstBuilder<'a>,
) -> FxHashMap<NodeId, Expression<'a>> {
    struct Take<'a, 'b> {
        ast: &'b AstBuilder<'a>,
        sources: FxHashMap<NodeId, Expression<'a>>,
    }
    impl<'a> VisitMut<'a> for Take<'a, '_> {
        fn visit_jsx_expression_container(&mut self, container: &mut JSXExpressionContainer<'a>) {
            if let Some(expression) = container.expression.as_expression() {
                let node = expression.node_id();
                let expression = container.expression.take_in(self.ast).into_expression();
                self.sources.insert(node, expression);
            }
        }
        fn visit_jsx_spread_child(&mut self, spread: &mut JSXSpreadChild<'a>) {
            let node = spread.expression.node_id();
            self.sources
                .insert(node, spread.expression.take_in(self.ast));
        }
        fn visit_jsx_spread_attribute(&mut self, spread: &mut JSXSpreadAttribute<'a>) {
            let node = spread.argument.node_id();
            self.sources.insert(node, spread.argument.take_in(self.ast));
        }
    }
    let mut take = Take {
        ast,
        sources: FxHashMap::default(),
    };
    take.visit_expression(root);
    take.sources
}

/// A template lowered in place: `(a = init, …, _$ssr(...))`.
pub(crate) fn template_in_place<'a>(
    cx: &mut Cx<'_, 'a>,
    layout: &TemplateLayout<'_>,
) -> Expression<'a> {
    let (value, temps) = build_template(cx, layout);
    sequence(cx.ast, layout.span, temps, value)
}

/// `_$ssr(_tmpl$N, ...values)` (values only for a template of several parts), and its temps.
#[allow(clippy::type_complexity)]
fn build_template<'a>(
    cx: &mut Cx<'_, 'a>,
    layout: &TemplateLayout<'_>,
) -> (Expression<'a>, Vec<(&'a str, Expression<'a>)>) {
    let ast = cx.ast;
    let span = layout.span;
    // Temps first: they are evaluated, and so their expressions taken, before the values.
    let temps = layout
        .temps
        .iter()
        .map(|temp| {
            let init = match &temp.init {
                Init::Child {
                    value,
                    span,
                    thunk,
                    escape,
                } => {
                    let mut value = cx.sources.take(*value);
                    if *thunk {
                        value = thunk_of(ast, *span, value);
                    }
                    if *escape {
                        cx.escaper.escape(&mut value, false, Literals::Top);
                    }
                    value
                }
                Init::Attribute(attribute) => {
                    let value = attribute_value(cx, attribute);
                    attribute_thunk(ast, attribute, value)
                }
                Init::Ref(value) => cx.sources.take(*value),
                Init::Group(members) => {
                    let bodies = ArenaVec::from_iter_in(
                        members.iter().map(|attribute| {
                            ArrayExpressionElement::from(attribute_value(cx, attribute))
                        }),
                        ast,
                    );
                    let array = Expression::new_array_expression(SPAN, bodies, ast);
                    let mut arguments = ArenaVec::with_capacity_in(2, ast);
                    arguments.push(Argument::from(thunk_of(ast, SPAN, array)));
                    arguments.push(Argument::from(Expression::new_numeric_literal(
                        SPAN,
                        members.len() as f64,
                        None,
                        ast,
                    )));
                    call(ast, SPAN, "_$ssrGroup", arguments)
                }
                Init::Component { layout, escape } => {
                    let mut value = build_component::component(cx, layout);
                    if *escape {
                        cx.escaper.escape(&mut value, false, Literals::Top);
                    }
                    value
                }
            };
            (Ident::from_str_in(&temp.name, ast).as_str(), init)
        })
        .collect();
    let mut arguments = ArenaVec::with_capacity_in(1 + layout.values.len(), ast);
    arguments.push(Argument::from(identifier(ast, span, &layout.template)));
    if layout.parts > 1 {
        for value in &layout.values {
            arguments.push(Argument::from(match value {
                Value::Temp { name, span } => identifier(ast, *span, name),
                Value::Attribute(attribute) => attribute_value(cx, attribute),
            }));
        }
    }
    (call(ast, span, "_$ssr", arguments), temps)
}

/// An attribute's value as written in place (or as a thunk's body).
fn attribute_value<'a>(cx: &mut Cx<'_, 'a>, attribute: &Attribute<'_>) -> Expression<'a> {
    let ast = cx.ast;
    let span = attribute.span;
    match &attribute.form {
        AttributeForm::Escaped {
            name,
            value,
            object,
        } => {
            let mut value = cx.sources.take(*value);
            if let Some(object) = object {
                value = fold_object(ast, value, object);
            }
            cx.escaper.escape(&mut value, true, Literals::Top);
            call_with(
                ast,
                span,
                "_$ssrAttribute",
                [string(ast, span, name), value],
            )
        }
        AttributeForm::Nullable {
            class,
            parameter,
            value,
        } => {
            let value = cx.sources.take(*value);
            let (key, serializer) = if *class {
                ("class", "_$ssrClassName")
            } else {
                ("style", "_$ssrStyle")
            };
            let serialized = call_with(ast, span, serializer, [identifier(ast, span, parameter)]);
            let attribute = call_with(
                ast,
                span,
                "_$ssrAttribute",
                [string(ast, span, key), serialized],
            );
            let test = Expression::new_binary_expression(
                span,
                identifier(ast, span, parameter),
                BinaryOperator::Equality,
                Expression::new_null_literal(span, ast),
                ast,
            );
            let body = Expression::new_conditional_expression(
                span,
                test,
                string(ast, span, ""),
                attribute,
                ast,
            );
            let arrow = concise_arrow(ast, span, parameter, body);
            Expression::new_call_expression(
                span,
                arrow,
                None,
                ArenaVec::from_value_in(Argument::from(value), ast),
                false,
                ast,
            )
        }
        AttributeForm::Quoted(value) => {
            let mut value = cx.sources.take(*value);
            cx.escaper.escape(&mut value, true, Literals::Top);
            value
        }
        AttributeForm::StyleSpread { value, object } => {
            let value = fold_object(ast, cx.sources.take(*value), object);
            call_with(ast, span, "_$ssrStyle", [value])
        }
        AttributeForm::ClassSpread { value, object } => {
            let value = fold_object(ast, cx.sources.take(*value), object);
            call_with(ast, span, "_$ssrClassName", [value])
        }
        AttributeForm::StyleObject { value, object } => {
            let value = fold_object(ast, cx.sources.take(*value), object);
            style_properties(ast, span, value, object, &mut cx.escaper)
        }
        AttributeForm::ClassObject { value, object } => {
            let value = fold_object(ast, cx.sources.take(*value), object);
            class_object(ast, span, value, object, &mut cx.escaper)
        }
    }
}

/// A dynamic attribute's thunk: `() => { return v; }`, or for a quoted value Babel's
/// `inlineCallExpression` (the plain callee of a zero-argument call).
fn attribute_thunk<'a>(
    ast: &AstBuilder<'a>,
    attribute: &Attribute<'_>,
    value: Expression<'a>,
) -> Expression<'a> {
    if attribute.form.quoted() {
        let span = value.span();
        if let Expression::CallExpression(call) = &value
            && call.arguments.is_empty()
            && is_plain_callee(&call.callee)
            && let Expression::CallExpression(call) = value
        {
            return call.unbox().callee;
        }
        return thunk_of(ast, span, value);
    }
    thunk_of(ast, attribute.span, value)
}

fn is_plain_callee(callee: &Expression<'_>) -> bool {
    !matches!(
        callee,
        Expression::CallExpression(_)
            | Expression::StaticMemberExpression(_)
            | Expression::ComputedMemberExpression(_)
            | Expression::PrivateFieldExpression(_)
    )
}

/// `_$ssrStyleProperty("k:", v)` for one property, `_$ssrStyleProperties("k:", v, …)` for
/// several: static keys escaped now, computed ones at runtime, values escaped as attribute text.
fn style_properties<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    object: &ObjectValue,
    escaper: &mut Escaper<'_, 'a>,
) -> Expression<'a> {
    let Expression::ObjectExpression(literal) = value else {
        unreachable!("planned as an object");
    };
    let mut arguments = ArenaVec::with_capacity_in(object.properties.len() * 2, ast);
    for (planned, property) in object.properties.iter().zip(literal.unbox().properties) {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            unreachable!("a spread object is written whole");
        };
        let property = property.unbox();
        let key = match &planned.key {
            ObjectKey::Static { name, .. } => string(
                ast,
                span,
                &format!("{}:", solid_html::escape_attribute(name)),
            ),
            ObjectKey::Computed { .. } => {
                let key = property.key.into_expression();
                let key = escaper.call(key, true);
                // `_$escape(key, true) + ":"`, spanned like the attribute.
                let key = rewrap(key, span);
                Expression::new_binary_expression(
                    span,
                    key,
                    BinaryOperator::Addition,
                    string(ast, span, ":"),
                    ast,
                )
            }
            ObjectKey::Unnamed { .. } | ObjectKey::Spread => {
                unreachable!("refused when laid out")
            }
        };
        let mut value = property.value;
        escaper.escape(&mut value, true, Literals::Escape);
        arguments.push(Argument::from(key));
        arguments.push(Argument::from(value));
    }
    let helper = if object.properties.len() == 1 {
        "_$ssrStyleProperty"
    } else {
        "_$ssrStyleProperties"
    };
    call(ast, span, helper, arguments)
}

/// Babel's `transformClasslistObject`: a static true key joins the text, a false one drops, any
/// other value is `value ? "key" : ""` (a computed key escaped at runtime); the result is a
/// string, the one value, or a template literal of them.
fn class_object<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    object: &ObjectValue,
    escaper: &mut Escaper<'_, 'a>,
) -> Expression<'a> {
    let Expression::ObjectExpression(literal) = value else {
        unreachable!("planned as an object");
    };
    let total = object.properties.len();
    let mut values: Vec<Expression<'a>> = Vec::new();
    let mut quasis = vec![String::new()];
    let spacer = |last: bool| if last { String::new() } else { " ".to_owned() };
    for (index, (planned, property)) in object
        .properties
        .iter()
        .zip(literal.unbox().properties)
        .enumerate()
    {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            unreachable!("a spread object is written whole");
        };
        let property = property.unbox();
        let last = index == total - 1;
        let pspan = property.span;
        let key = match &planned.key {
            ObjectKey::Static { name, quoted: true } => Some(solid_html::escape_attribute(name)),
            ObjectKey::Static {
                name,
                quoted: false,
            } => Some(name.clone()),
            ObjectKey::Computed { .. } => None,
            ObjectKey::Unnamed { .. } | ObjectKey::Spread => unreachable!("refused when laid out"),
        };
        let runtime_key = |escaper: &mut Escaper<'_, 'a>, property_key: PropertyKey<'a>| {
            rewrap(escaper.call(property_key.into_expression(), true), pspan)
        };
        if let Some(ConfidentValue::Bool(flag)) = planned.evaluated {
            if !flag {
                continue;
            }
            match key {
                Some(key) => {
                    let text = quasis.last_mut().expect("never empty");
                    if index > 0 {
                        text.push(' ');
                    }
                    text.push_str(&key);
                    if !last {
                        text.push(' ');
                    }
                }
                None => {
                    values.push(runtime_key(escaper, property.key));
                    quasis.push(spacer(last));
                }
            }
            continue;
        }
        let key = match key {
            Some(key) => string(ast, pspan, &key),
            None => runtime_key(escaper, property.key),
        };
        values.push(Expression::new_conditional_expression(
            pspan,
            property.value,
            key,
            string(ast, pspan, ""),
            ast,
        ));
        quasis.push(spacer(last));
    }
    if values.is_empty() {
        return string(ast, span, &quasis[0]);
    }
    if values.len() == 1 && quasis[0].is_empty() && quasis[1].is_empty() {
        return values.pop().expect("one value");
    }
    template_literal(ast, span, quasis, values)
}

/// A template literal of these static parts (unspanned) and values.
fn template_literal<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    quasis: Vec<String>,
    values: Vec<Expression<'a>>,
) -> Expression<'a> {
    let count = quasis.len();
    let quasis = ArenaVec::from_iter_in(
        quasis.into_iter().enumerate().map(|(index, cooked)| {
            let raw = cooked
                .replace('\\', "\\\\")
                .replace('`', "\\`")
                .replace("${", "\\${");
            TemplateElement::new(
                SPAN,
                TemplateElementValue {
                    raw: Str::from_str_in(&raw, ast),
                    cooked: Some(Str::from_str_in(&cooked, ast).into()),
                },
                index == count - 1,
                ast,
            )
        }),
        ast,
    );
    Expression::new_template_literal(span, quasis, ArenaVec::from_iter_in(values, ast), ast)
}

/// An object attribute value with the confident values Babel folds replaced by their literals.
fn fold_object<'a>(
    ast: &AstBuilder<'a>,
    value: Expression<'a>,
    object: &ObjectValue,
) -> Expression<'a> {
    if !object.folds() {
        return value;
    }
    let folds: Vec<(u32, Fold)> = object
        .properties
        .iter()
        .enumerate()
        .filter_map(|(index, property)| Some((index as u32, property.fold.clone()?)))
        .collect();
    apply_fold(ast, value, &Fold::Object(folds))
}

fn apply_fold<'a>(ast: &AstBuilder<'a>, mut value: Expression<'a>, fold: &Fold) -> Expression<'a> {
    match fold {
        Fold::Literal(literal) => folded(ast, value.span(), literal),
        Fold::Object(folds) => {
            let Expression::ObjectExpression(object) = &mut value else {
                unreachable!("planned as an object");
            };
            for (index, fold) in folds {
                let ObjectPropertyKind::ObjectProperty(property) =
                    &mut object.properties[*index as usize]
                else {
                    unreachable!("a spread does not fold");
                };
                let inner = property.value.take_in(ast);
                property.value = apply_fold(ast, inner, fold);
            }
            value
        }
    }
}

/// A confident value as the literal Babel folds it to, spanned like its expression.
fn folded<'a>(ast: &AstBuilder<'a>, span: Span, value: &Confident) -> Expression<'a> {
    match value {
        Confident::Str(text) => string(ast, span, text),
        Confident::Num(value) => Expression::new_numeric_literal(span, *value, None, ast),
        Confident::Bool(value) => Expression::new_boolean_literal(span, *value, ast),
    }
}

/// `escape(...)` re-spanned (its callee and its `true`): a key escaped at runtime carries the
/// span of what it is written for, not of the key.
fn rewrap(mut call: Expression<'_>, span: Span) -> Expression<'_> {
    if let Expression::CallExpression(escape) = &mut call {
        escape.span = span;
        if let Expression::Identifier(callee) = &mut escape.callee {
            callee.span = span;
        }
        if let Some(Argument::BooleanLiteral(flag)) = escape.arguments.get_mut(1) {
            flag.span = span;
        }
    }
    call
}

/// `() => { return value; }`, every node spanned `span`.
pub(crate) fn thunk_of<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
) -> Expression<'a> {
    let statements =
        ArenaVec::from_value_in(Statement::new_return_statement(span, Some(value), ast), ast);
    let body = FunctionBody::boxed(span, ArenaVec::new_in(ast), statements, ast);
    arrow(
        ast,
        span,
        ArenaVec::new_in(ast),
        ArrowFunctionBody::FunctionBody(body),
    )
}

/// `(parameter) => body`, every node spanned `span`.
fn concise_arrow<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    parameter: &str,
    body: Expression<'a>,
) -> Expression<'a> {
    let parameter = FormalParameter::new(
        span,
        ArenaVec::new_in(ast),
        BindingPattern::new_binding_identifier(span, Ident::from_str_in(parameter, ast), ast),
        None,
        None,
        false,
        None,
        false,
        false,
        ast,
    );
    arrow(
        ast,
        span,
        ArenaVec::from_value_in(parameter, ast),
        ArrowFunctionBody::from(body),
    )
}

pub(crate) fn arrow<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    parameters: ArenaVec<'a, FormalParameter<'a>>,
    body: ArrowFunctionBody<'a>,
) -> Expression<'a> {
    let params = FormalParameters::boxed(
        span,
        FormalParameterKind::ArrowFormalParameters,
        parameters,
        None,
        ast,
    );
    Expression::new_arrow_function_expression(span, false, None, params, None, body, ast)
}

pub(crate) fn call<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: &str,
    arguments: ArenaVec<'a, Argument<'a>>,
) -> Expression<'a> {
    Expression::new_call_expression(
        span,
        identifier(ast, span, callee),
        None,
        arguments,
        false,
        ast,
    )
}

pub(crate) fn call_with<'a, const N: usize>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: &str,
    arguments: [Expression<'a>; N],
) -> Expression<'a> {
    call(
        ast,
        span,
        callee,
        ArenaVec::from_iter_in(arguments.into_iter().map(Argument::from), ast),
    )
}

pub(crate) fn identifier<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Expression<'a> {
    Expression::new_identifier(span, Ident::from_str_in(name, ast), ast)
}

pub(crate) fn string<'a>(ast: &AstBuilder<'a>, span: Span, value: &str) -> Expression<'a> {
    Expression::new_string_literal(span, Str::from_str_in(value, ast), None, ast)
}

fn declarator<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    init: Option<Expression<'a>>,
) -> VariableDeclarator<'a> {
    VariableDeclarator::new(
        span,
        BindingPattern::new_binding_identifier(span, Ident::from_str_in(name, ast), ast),
        None,
        init,
        false,
        ast,
    )
}

/// `var a = init, b = init;` (or `var a, b;` without initializers), spanned `span`.
pub fn var_declaration<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    declarators: impl IntoIterator<Item = (&'a str, Option<Expression<'a>>)>,
) -> Statement<'a> {
    let declarators = ArenaVec::from_iter_in(
        declarators
            .into_iter()
            .map(|(name, init)| declarator(ast, span, name, init)),
        ast,
    );
    Statement::VariableDeclaration(VariableDeclaration::boxed(
        span,
        VariableDeclarationKind::Var,
        declarators,
        false,
        ast,
    ))
}

/// `var a, b;`: the temps a scope declares bare, in the order they were pushed (Babel's
/// `Scope.push`, one declaration per scope); `None` without any.
pub fn bare_vars<'a>(ast: &AstBuilder<'a>, names: &[&str]) -> Option<Statement<'a>> {
    if names.is_empty() {
        return None;
    }
    let names: Vec<&'a str> = names
        .iter()
        .map(|name| Ident::from_str_in(name, ast).as_str())
        .collect();
    Some(var_declaration(
        ast,
        SPAN,
        names.into_iter().map(|name| (name, None)),
    ))
}

/// The helper imports, the program's bare temps, then the template declarations: legacy's
/// prelude (`prepend_helpers`).
pub fn build_prelude<'a>(
    ast: &AstBuilder<'a>,
    imports: &Imports,
    layout: &Layout,
    program_vars: &[&str],
) -> Vec<Statement<'a>> {
    let span = SPAN;
    let mut statements = Vec::with_capacity(layout.templates.len() + 4);
    for import in imports.sorted() {
        let specifier = ImportDeclarationSpecifier::new_import_specifier(
            span,
            ModuleExportName::new_identifier_name(
                span,
                Ident::from_str_in(&import.imported, ast),
                ast,
            ),
            BindingIdentifier::new(span, Ident::from_str_in(&import.local, ast), ast),
            ImportOrExportKind::Value,
            ast,
        );
        statements.push(Statement::ImportDeclaration(ImportDeclaration::boxed(
            span,
            Some(ArenaVec::from_value_in(specifier, ast)),
            StringLiteral::new(span, Str::from_str_in(&import.module, ast), None, ast),
            None,
            None,
            ImportOrExportKind::Value,
            ast,
        )));
    }
    statements.extend(bare_vars(ast, program_vars));
    for template in &layout.templates {
        // One part is a string, several an array of strings.
        let init = match template.parts.as_slice() {
            [part] => string(ast, span, part),
            parts => Expression::new_array_expression(
                span,
                ArenaVec::from_iter_in(
                    parts
                        .iter()
                        .map(|part| ArrayExpressionElement::from(string(ast, span, part))),
                    ast,
                ),
                ast,
            ),
        };
        let name = Ident::from_str_in(&template.name, ast).as_str();
        statements.push(var_declaration(ast, span, [(name, Some(init))]));
    }
    statements
}
