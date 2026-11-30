//! The node constructors the lowering uses, over oxc's per-type constructors (the same calls
//! legacy's builder makes, so the trees are the same).

use oxc_allocator::{Allocator, ArenaBox, ArenaVec};
use oxc_ast::{ast::*, builder::AstBuilder as OxcAstBuilder};
use oxc_span::Span;
use oxc_str::{Ident, JSStr, Str};
use oxc_syntax::operator::{AssignmentOperator, BinaryOperator, LogicalOperator, UnaryOperator};

#[derive(Clone, Copy)]
pub(crate) struct Builder<'a> {
    allocator: &'a Allocator,
}

impl<'a> Builder<'a> {
    pub(crate) fn new(allocator: &'a Allocator) -> Self {
        Self { allocator }
    }

    fn inner(&self) -> OxcAstBuilder<'a> {
        OxcAstBuilder::new(self.allocator)
    }

    pub(crate) fn vec<T>(&self) -> ArenaVec<'a, T> {
        ArenaVec::new_in(&self.inner())
    }

    pub(crate) fn vec1<T>(&self, value: T) -> ArenaVec<'a, T> {
        ArenaVec::from_value_in(value, &self.inner())
    }

    pub(crate) fn vec_with_capacity<T>(&self, capacity: usize) -> ArenaVec<'a, T> {
        ArenaVec::with_capacity_in(capacity, &self.inner())
    }

    pub(crate) fn vec_from_iter<T, I>(&self, iter: I) -> ArenaVec<'a, T>
    where
        I: IntoIterator<Item = T>,
    {
        ArenaVec::from_iter_in(iter, &self.inner())
    }

    pub(crate) fn ident(&self, value: &str) -> Ident<'a> {
        Ident::from_str_in(value, &self.inner())
    }

    pub(crate) fn str(&self, value: &str) -> Str<'a> {
        Str::from_str_in(value, &self.inner())
    }

    pub(crate) fn concat_js_str<const N: usize>(&self, parts: [JSStr<'_>; N]) -> JSStr<'a> {
        JSStr::from_js_strs_array_in(parts, &self.inner())
    }

    pub(crate) fn expression_template_literal(
        &self,
        span: Span,
        quasis: ArenaVec<'a, TemplateElement<'a>>,
        expressions: ArenaVec<'a, Expression<'a>>,
    ) -> Expression<'a> {
        Expression::new_template_literal(span, quasis, expressions, &self.inner())
    }

    pub(crate) fn alloc<T>(&self, value: T) -> ArenaBox<'a, T> {
        ArenaBox::new_in(value, &self.inner())
    }

    pub(crate) fn alloc_identifier_reference(
        &self,
        span: Span,
        name: impl Into<Ident<'a>>,
    ) -> ArenaBox<'a, IdentifierReference<'a>> {
        IdentifierReference::boxed(span, name, &self.inner())
    }

    pub(crate) fn jsx_identifier(&self, span: Span, name: impl Into<Str<'a>>) -> JSXIdentifier<'a> {
        JSXIdentifier::new(span, name, &self.inner())
    }

    pub(crate) fn expression_boolean_literal(&self, span: Span, value: bool) -> Expression<'a> {
        Expression::new_boolean_literal(span, value, &self.inner())
    }

    pub(crate) fn expression_null_literal(&self, span: Span) -> Expression<'a> {
        Expression::new_null_literal(span, &self.inner())
    }

    pub(crate) fn expression_string_literal(
        &self,
        span: Span,
        value: impl Into<JSStr<'a>>,
        raw: Option<Str<'a>>,
    ) -> Expression<'a> {
        Expression::new_string_literal(span, value, raw, &self.inner())
    }

    pub(crate) fn expression_binary(
        &self,
        span: Span,
        left: Expression<'a>,
        operator: BinaryOperator,
        right: Expression<'a>,
    ) -> Expression<'a> {
        Expression::new_binary_expression(span, left, operator, right, &self.inner())
    }

    pub(crate) fn expression_call(
        &self,
        span: Span,
        callee: Expression<'a>,
        arguments: ArenaVec<'a, Argument<'a>>,
    ) -> Expression<'a> {
        Expression::new_call_expression(span, callee, None, arguments, false, &self.inner())
    }

    pub(crate) fn statement_expression(
        &self,
        span: Span,
        expression: Expression<'a>,
    ) -> Statement<'a> {
        Statement::new_expression_statement(span, expression, &self.inner())
    }

    pub(crate) fn statement_return(
        &self,
        span: Span,
        argument: Option<Expression<'a>>,
    ) -> Statement<'a> {
        Statement::new_return_statement(span, argument, &self.inner())
    }

    pub(crate) fn binding_pattern_binding_identifier(
        &self,
        span: Span,
        name: impl Into<Ident<'a>>,
    ) -> BindingPattern<'a> {
        BindingPattern::new_binding_identifier(span, name, &self.inner())
    }

    pub(crate) fn formal_parameters(
        &self,
        span: Span,
        items: ArenaVec<'a, FormalParameter<'a>>,
    ) -> FormalParameters<'a> {
        FormalParameters::new(
            span,
            FormalParameterKind::ArrowFormalParameters,
            items,
            None,
            &self.inner(),
        )
    }

    /// A plain parameter: no decorators, type, initializer or modifiers.
    pub(crate) fn formal_parameter(
        &self,
        span: Span,
        pattern: BindingPattern<'a>,
    ) -> FormalParameter<'a> {
        FormalParameter::new(
            span,
            self.vec(),
            pattern,
            None,
            None,
            false,
            None,
            false,
            false,
            &self.inner(),
        )
    }

    pub(crate) fn function_body(
        &self,
        span: Span,
        statements: ArenaVec<'a, Statement<'a>>,
    ) -> FunctionBody<'a> {
        FunctionBody::new(span, self.vec(), statements, &self.inner())
    }

    /// An arrow function; with `expression`, a body of one expression statement becomes the
    /// arrow's expression body.
    pub(crate) fn expression_arrow_function(
        &self,
        span: Span,
        expression: bool,
        params: FormalParameters<'a>,
        mut body: FunctionBody<'a>,
    ) -> Expression<'a> {
        let arrow_body = if expression && body.directives.is_empty() && body.statements.len() == 1 {
            match body.statements.pop().expect("arrow body length checked") {
                Statement::ExpressionStatement(statement) => statement.unbox().expression.into(),
                statement => {
                    body.statements.push(statement);
                    ArrowFunctionBody::FunctionBody(ArenaBox::new_in(body, &self.inner()))
                }
            }
        } else {
            ArrowFunctionBody::FunctionBody(ArenaBox::new_in(body, &self.inner()))
        };
        Expression::new_arrow_function_expression(
            span,
            false,
            None,
            ArenaBox::new_in(params, &self.inner()),
            None,
            arrow_body,
            &self.inner(),
        )
    }

    pub(crate) fn jsx_attribute_item_expression(
        &self,
        span: Span,
        name: &str,
        expression: Expression<'a>,
    ) -> JSXAttributeItem<'a> {
        JSXAttributeItem::Attribute(JSXAttribute::boxed(
            span,
            JSXAttributeName::Identifier(JSXIdentifier::boxed(span, self.str(name), &self.inner())),
            Some(JSXAttributeValue::ExpressionContainer(
                JSXExpressionContainer::boxed(span, expression.into(), &self.inner()),
            )),
            &self.inner(),
        ))
    }

    /// An element named by an identifier reference; one span on the element, its opening and
    /// closing elements and both names.
    pub(crate) fn expression_jsx_element(
        &self,
        span: Span,
        name: &str,
        attributes: ArenaVec<'a, JSXAttributeItem<'a>>,
        children: ArenaVec<'a, JSXChild<'a>>,
    ) -> Expression<'a> {
        let opening_name = JSXElementName::IdentifierReference(IdentifierReference::boxed(
            span,
            self.ident(name),
            &self.inner(),
        ));
        let closing_name = JSXElementName::IdentifierReference(IdentifierReference::boxed(
            span,
            self.ident(name),
            &self.inner(),
        ));
        Expression::JSXElement(JSXElement::boxed(
            span,
            JSXOpeningElement::boxed(span, opening_name, None, attributes, &self.inner()),
            children,
            Some(JSXClosingElement::boxed(span, closing_name, &self.inner())),
            &self.inner(),
        ))
    }

    /// An element or fragment as itself, anything else in an expression container.
    pub(crate) fn jsx_child_expression(
        &self,
        span: Span,
        expression: Expression<'a>,
    ) -> JSXChild<'a> {
        match expression {
            Expression::JSXElement(element) => JSXChild::Element(element),
            Expression::JSXFragment(fragment) => JSXChild::Fragment(fragment),
            expression => {
                JSXChild::new_expression_container(span, expression.into(), &self.inner())
            }
        }
    }

    pub(crate) fn expression_jsx_fragment(
        &self,
        span: Span,
        children: ArenaVec<'a, JSXChild<'a>>,
    ) -> Expression<'a> {
        Expression::JSXFragment(JSXFragment::boxed(
            span,
            JSXOpeningFragment::new(span, &self.inner()),
            children,
            JSXClosingFragment::new(span, &self.inner()),
            &self.inner(),
        ))
    }

    pub(crate) fn alloc_static_member_expression(
        &self,
        span: Span,
        object: Expression<'a>,
        property: IdentifierName<'a>,
        optional: bool,
    ) -> ArenaBox<'a, StaticMemberExpression<'a>> {
        StaticMemberExpression::boxed(span, object, property, optional, &self.inner())
    }

    pub(crate) fn alloc_string_literal(
        &self,
        span: Span,
        value: impl Into<JSStr<'a>>,
        raw: Option<Str<'a>>,
    ) -> ArenaBox<'a, StringLiteral<'a>> {
        StringLiteral::boxed(span, value, raw, &self.inner())
    }

    pub(crate) fn alloc_variable_declaration(
        &self,
        span: Span,
        kind: VariableDeclarationKind,
        declarations: ArenaVec<'a, VariableDeclarator<'a>>,
        declare: bool,
    ) -> ArenaBox<'a, VariableDeclaration<'a>> {
        VariableDeclaration::boxed(span, kind, declarations, declare, &self.inner())
    }

    pub(crate) fn expression_assignment(
        &self,
        span: Span,
        operator: AssignmentOperator,
        left: AssignmentTarget<'a>,
        right: Expression<'a>,
    ) -> Expression<'a> {
        Expression::new_assignment_expression(span, operator, left, right, &self.inner())
    }

    pub(crate) fn expression_identifier(
        &self,
        span: Span,
        name: impl Into<Ident<'a>>,
    ) -> Expression<'a> {
        Expression::new_identifier(span, name, &self.inner())
    }

    pub(crate) fn expression_logical(
        &self,
        span: Span,
        left: Expression<'a>,
        operator: LogicalOperator,
        right: Expression<'a>,
    ) -> Expression<'a> {
        Expression::new_logical_expression(span, left, operator, right, &self.inner())
    }

    pub(crate) fn expression_object(
        &self,
        span: Span,
        properties: ArenaVec<'a, ObjectPropertyKind<'a>>,
    ) -> Expression<'a> {
        Expression::new_object_expression(span, properties, &self.inner())
    }

    pub(crate) fn expression_unary(
        &self,
        span: Span,
        operator: UnaryOperator,
        argument: Expression<'a>,
    ) -> Expression<'a> {
        Expression::new_unary_expression(span, operator, argument, &self.inner())
    }

    pub(crate) fn identifier_name(
        &self,
        span: Span,
        name: impl Into<Ident<'a>>,
    ) -> IdentifierName<'a> {
        IdentifierName::new(span, name, &self.inner())
    }

    pub(crate) fn jsx_attribute_item_string(
        &self,
        span: Span,
        name: &str,
        value: impl Into<JSStr<'a>>,
    ) -> JSXAttributeItem<'a> {
        JSXAttributeItem::Attribute(JSXAttribute::boxed(
            span,
            JSXAttributeName::Identifier(JSXIdentifier::boxed(span, self.str(name), &self.inner())),
            Some(JSXAttributeValue::StringLiteral(
                self.alloc_string_literal(span, value, None),
            )),
            &self.inner(),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn object_property_kind_object_property(
        &self,
        span: Span,
        kind: PropertyKind,
        key: PropertyKey<'a>,
        value: Expression<'a>,
        method: bool,
        shorthand: bool,
        computed: bool,
    ) -> ObjectPropertyKind<'a> {
        ObjectPropertyKind::new_object_property(
            span,
            kind,
            property_key(key, computed),
            value,
            method,
            shorthand,
            &self.inner(),
        )
    }

    pub(crate) fn statement_block(
        &self,
        span: Span,
        body: ArenaVec<'a, Statement<'a>>,
    ) -> Statement<'a> {
        Statement::new_block_statement(span, body, &self.inner())
    }

    pub(crate) fn statement_if(
        &self,
        span: Span,
        test: Expression<'a>,
        consequent: Statement<'a>,
        alternate: Option<Statement<'a>>,
    ) -> Statement<'a> {
        Statement::new_if_statement(span, test, consequent, alternate, &self.inner())
    }

    pub(crate) fn template_element(
        &self,
        span: Span,
        value: TemplateElementValue<'a>,
        tail: bool,
    ) -> TemplateElement<'a> {
        TemplateElement::new(span, value, tail, &self.inner())
    }

    pub(crate) fn variable_declarator(
        &self,
        span: Span,
        _kind: VariableDeclarationKind,
        id: BindingPattern<'a>,
        type_annotation: Option<ArenaBox<'a, TSTypeAnnotation<'a>>>,
        init: Option<Expression<'a>>,
        definite: bool,
    ) -> VariableDeclarator<'a> {
        VariableDeclarator::new(span, id, type_annotation, init, definite, &self.inner())
    }

    pub(crate) fn vec_from_array<T, const N: usize>(&self, values: [T; N]) -> ArenaVec<'a, T> {
        ArenaVec::from_array_in(values, &self.inner())
    }
}

fn property_key(key: PropertyKey<'_>, computed: bool) -> PropertyKey<'_> {
    match (key, computed) {
        (PropertyKey::StringLiteral(literal), false) => PropertyKey::StaticStringLiteral(literal),
        (PropertyKey::NumericLiteral(literal), false) => PropertyKey::StaticNumericLiteral(literal),
        (PropertyKey::BigIntLiteral(literal), false) => PropertyKey::StaticBigIntLiteral(literal),
        (PropertyKey::StaticStringLiteral(literal), true) => PropertyKey::StringLiteral(literal),
        (PropertyKey::StaticNumericLiteral(literal), true) => PropertyKey::NumericLiteral(literal),
        (PropertyKey::StaticBigIntLiteral(literal), true) => PropertyKey::BigIntLiteral(literal),
        (key, _) => key,
    }
}
