//! The plans of components and fragments: what legacy's `shared/component*.rs`, `refs.rs` and
//! `fragment.rs` decide from the untouched tree.

use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use oxc_span::{GetSpan, Span};
use solid_semantic::Shadowing;
use solid_syntax::Module;

use crate::build::{Builder, is_condition_shape, is_plain_zero_arg_call};
use crate::text::{decode_jsx_attribute_entities, trim_jsx_text};
use crate::{
    Callee, Component, ComponentChild, ComponentRef, ExprRef, Fragment, FragmentChild, Hole,
    PlanNode, PlanOptions, PropEntry, PropForm, Unsupported,
};

/// The runtime modules a `<Show>` import is lowered from.
const SOLID_SOURCES: [&str; 2] = ["solid-js", "@solidjs/web"];

/// The tag names `lowerShow` may rewrite: the locals of every `Show` import from the runtime,
/// and `Show` itself when it is a built-in. A superset of what legacy rewrites (it also checks
/// that the tag resolves to that import), shared with the precheck so both refuse the same tags.
pub(crate) fn show_tags<'m>(module: &'m Module<'_>, options: &PlanOptions<'_>) -> Vec<&'m str> {
    let Some(module_name) = options.lower_show else {
        return Vec::new();
    };
    let mut tags = Vec::new();
    for statement in &module.program.body {
        let Statement::ImportDeclaration(import) = statement else {
            continue;
        };
        let source = import.source.value.as_str().unwrap_or_default();
        if !SOLID_SOURCES.contains(&source) && source != module_name {
            continue;
        }
        for specifier in import.specifiers.iter().flatten() {
            if let ImportDeclarationSpecifier::ImportSpecifier(specifier) = specifier
                && specifier.imported.name() == "Show"
            {
                tags.push(specifier.local.name.as_str());
            }
        }
    }
    if options.built_ins.iter().any(|built_in| built_in == "Show") {
        tags.push("Show");
    }
    tags
}

/// Babel's `isComponent` on a tag: a capitalized, `_` or `$` initial, a member expression or
/// `this`.
pub(crate) fn is_component_tag(name: &JSXElementName<'_>) -> bool {
    match name {
        JSXElementName::Identifier(_) | JSXElementName::NamespacedName(_) => false,
        JSXElementName::IdentifierReference(identifier) => identifier
            .name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_uppercase() || first == '_' || first == '$'),
        JSXElementName::MemberExpression(_) | JSXElementName::ThisExpression(_) => true,
    }
}

/// Full HTML entity decoding (named, numeric and the semicolon-less legacy forms), as the
/// transform decodes component and fragment text.
fn decode_html_entities(value: &str) -> String {
    htmlize::unescape(value).into_owned()
}

impl Builder<'_, '_> {
    /// An element of either kind.
    pub(crate) fn node(
        &self,
        element: &JSXElement<'_>,
        root: bool,
    ) -> Result<PlanNode, Unsupported> {
        if is_component_tag(&element.opening_element.name) {
            self.component(element, root).map(PlanNode::Component)
        } else {
            self.element(element).map(PlanNode::Element)
        }
    }

    fn component(&self, element: &JSXElement<'_>, root: bool) -> Result<Component, Unsupported> {
        let opening = &element.opening_element;
        let callee = self.callee(&opening.name, root)?;
        let mut props = Vec::with_capacity(opening.attributes.len() + 1);
        for item in &opening.attributes {
            let attribute = match item {
                JSXAttributeItem::Attribute(attribute) => attribute,
                JSXAttributeItem::SpreadAttribute(spread) => {
                    self.check_expression(&spread.argument, spread.span)?;
                    props.push(PropEntry::Spread {
                        value: ExprRef(spread.argument.node_id()),
                        span: spread.span,
                        dynamic: self.dynamic(&spread.argument)?.is_dynamic(false, false),
                    });
                    continue;
                }
            };
            if let Some(entry) = self.prop(attribute)? {
                props.push(entry);
            }
        }
        let children = self.component_children(&element.children)?;
        Ok(Component {
            node: element.node_id(),
            span: element.span,
            opening_span: opening.span,
            callee,
            label: tag_label(&opening.name),
            props,
            children,
            children_span: element
                .children
                .first()
                .map_or(Span::new(0, 0), GetSpan::span),
        })
    }

    /// The callee of a component tag.
    fn callee(&self, name: &JSXElementName<'_>, root: bool) -> Result<Callee, Unsupported> {
        match name {
            JSXElementName::IdentifierReference(identifier) => {
                let name = identifier.name.as_str();
                if self.show_tags.contains(&name) {
                    return Err(Unsupported::new(identifier.span, "Show lowering"));
                }
                if !self
                    .options
                    .built_ins
                    .iter()
                    .any(|built_in| built_in == name)
                {
                    return Ok(Callee::Identifier(name.to_owned()));
                }
                match self.shadowing.get(identifier.node_id()) {
                    Some(Shadowing::Shadowed) => Ok(Callee::Identifier(name.to_owned())),
                    Some(Shadowing::Unshadowed) => Ok(Callee::BuiltIn(name.to_owned())),
                    Some(Shadowing::Unknown) | None => Err(Unsupported::new(
                        identifier.span,
                        "built-in the transform may see as shadowed",
                    )),
                }
            }
            JSXElementName::MemberExpression(member) => self.member_callee(member, root),
            JSXElementName::ThisExpression(this) => self.this_callee(this.span, root),
            JSXElementName::Identifier(_) | JSXElementName::NamespacedName(_) => {
                unreachable!("not a component tag")
            }
        }
    }

    /// A member tag: its object identifiers are never aliased as built-ins.
    fn member_callee(
        &self,
        member: &JSXMemberExpression<'_>,
        root: bool,
    ) -> Result<Callee, Unsupported> {
        let object = match &member.object {
            JSXMemberExpressionObject::IdentifierReference(identifier) => {
                Callee::Identifier(identifier.name.to_string())
            }
            JSXMemberExpressionObject::MemberExpression(inner) => {
                self.member_callee(inner, root)?
            }
            JSXMemberExpressionObject::ThisExpression(this) => self.this_callee(this.span, root)?,
        };
        Ok(Callee::Member {
            object: Box::new(object),
            property: member.property.name.to_string(),
            span: member.span,
        })
    }

    /// `this` stays as written only in the root's own tag; elsewhere it is captured.
    fn this_callee(&self, span: Span, root: bool) -> Result<Callee, Unsupported> {
        if root {
            Ok(Callee::This(span))
        } else {
            Err(Unsupported::new(span, "this in a root"))
        }
    }

    /// One attribute of a component, or `None` for a `ref` the transform drops.
    fn prop(&self, attribute: &JSXAttribute<'_>) -> Result<Option<PropEntry>, Unsupported> {
        let name = match &attribute.name {
            JSXAttributeName::Identifier(name) => name.name.to_string(),
            JSXAttributeName::NamespacedName(name) => {
                format!("{}:{}", name.namespace.name, name.name.name)
            }
        };
        let span = attribute.span;
        let is_ref = name == "ref";
        Ok(match &attribute.value {
            // `true` and strings are never a ref target.
            None if is_ref => None,
            None => Some(PropEntry::Bare { name, span }),
            Some(JSXAttributeValue::StringLiteral(_)) if is_ref => None,
            Some(JSXAttributeValue::StringLiteral(literal)) => {
                let text = literal
                    .value
                    .as_str()
                    .ok_or_else(|| Unsupported::new(literal.span, "lone surrogate"))?;
                Some(PropEntry::Text {
                    name,
                    span,
                    value: decode_jsx_attribute_entities(text),
                    value_span: literal.span,
                })
            }
            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                let Some(expression) = container.expression.as_expression() else {
                    return Err(Unsupported::new(container.span, "empty component prop"));
                };
                self.check_expression(expression, container.span)?;
                if is_ref {
                    let entry = self.component_ref(expression, span)?;
                    // An assignable target is read twice (its value, then the assignment).
                    if matches!(
                        entry,
                        Some(PropEntry::Ref {
                            kind: ComponentRef::Assignable,
                            ..
                        })
                    ) && crate::build::contains_jsx(|find| find.visit_expression(expression))
                    {
                        return Err(Unsupported::new(span, "JSX in a ref"));
                    }
                    return Ok(entry);
                }
                // Babel's `isDynamic(value, { checkMember: true, checkTags: true })`.
                let dynamic = self.dynamic(expression)?.is_dynamic(true, true);
                let form = if !dynamic {
                    PropForm::Static
                } else if self.options.wrap_conditionals && is_condition_shape(expression) {
                    PropForm::Condition(self.condition(expression)?)
                } else if is_zero_arg_arrow_call(expression) {
                    PropForm::InlinedCall
                } else {
                    PropForm::Getter
                };
                Some(PropEntry::Value {
                    name,
                    span,
                    value: ExprRef(expression.node_id()),
                    form,
                })
            }
            Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => {
                return Err(Unsupported::new(span, "JSX attribute value"));
            }
        })
    }

    /// `refs.rs`: how a component ref applies, TypeScript wrappers looked through.
    fn component_ref(
        &self,
        expression: &Expression<'_>,
        span: Span,
    ) -> Result<Option<PropEntry>, Unsupported> {
        let mut target = expression;
        loop {
            target = match target {
                Expression::TSAsExpression(inner) => &inner.expression,
                Expression::TSNonNullExpression(inner) => &inner.expression,
                Expression::TSSatisfiesExpression(inner) => &inner.expression,
                _ => break,
            };
        }
        let kind = match target {
            Expression::Identifier(identifier) => {
                if self
                    .binding(identifier)?
                    .is_some_and(|binding| binding.is_const)
                {
                    ComponentRef::Direct
                } else {
                    ComponentRef::Assignable
                }
            }
            Expression::ArrowFunctionExpression(_)
            | Expression::FunctionExpression(_)
            | Expression::ArrayExpression(_) => ComponentRef::Direct,
            Expression::CallExpression(_) => ComponentRef::Call,
            // oxc keeps `a?.b` in a chain, so a member outside one is never optional.
            Expression::StaticMemberExpression(_) => ComponentRef::Assignable,
            Expression::ComputedMemberExpression(member) if !member.optional => {
                ComponentRef::Assignable
            }
            Expression::ChainExpression(chain)
                if matches!(&chain.expression, ChainElement::StaticMemberExpression(member)
                    if member.optional && matches!(member.object, Expression::Identifier(_))) =>
            {
                ComponentRef::Assignable
            }
            // No assignment fallback exists: the transform drops the prop.
            _ => return Ok(None),
        };
        Ok(Some(PropEntry::Ref {
            span,
            value: ExprRef(expression.node_id()),
            kind,
        }))
    }

    /// `component_children.rs`: the children in source order.
    fn component_children(
        &self,
        children: &[JSXChild<'_>],
    ) -> Result<Vec<ComponentChild>, Unsupported> {
        let mut planned = Vec::with_capacity(children.len());
        for child in children {
            match child {
                JSXChild::Text(text) => {
                    let value = decode_html_entities(&trim_jsx_text(&text.value));
                    if !value.is_empty() {
                        planned.push(ComponentChild::Text {
                            value,
                            span: text.span,
                        });
                    }
                }
                JSXChild::ExpressionContainer(container) => {
                    let Some(expression) = container.expression.as_expression() else {
                        self.check_pragma(container)?;
                        continue;
                    };
                    self.check_expression(expression, container.span)?;
                    let dynamic = self.dynamic(expression)?.is_dynamic(true, true);
                    let condition = if dynamic
                        && self.options.wrap_conditionals
                        && is_condition_shape(expression)
                    {
                        Some(self.condition(expression)?)
                    } else {
                        None
                    };
                    planned.push(ComponentChild::Expression {
                        value: ExprRef(expression.node_id()),
                        span: container.span,
                        dynamic,
                        condition,
                    });
                }
                JSXChild::Element(element) => {
                    planned.push(ComponentChild::Node(self.node(element, false)?));
                }
                JSXChild::Fragment(fragment) => {
                    let fragment = self.fragment(fragment)?;
                    if splits_a_written_call(&fragment) {
                        return Err(Unsupported::new(
                            fragment.span,
                            "fragment of a called arrow",
                        ));
                    }
                    planned.push(ComponentChild::Node(PlanNode::Fragment(fragment)));
                }
                JSXChild::Spread(spread) => {
                    self.check_expression(&spread.expression, spread.span)?;
                    planned.push(ComponentChild::Spread {
                        value: ExprRef(spread.expression.node_id()),
                        dynamic: self.dynamic(&spread.expression)?.is_dynamic(false, false),
                    });
                }
            }
        }
        Ok(planned)
    }

    /// `fragment.rs`: a fragment's children.
    pub(crate) fn fragment(&self, fragment: &JSXFragment<'_>) -> Result<Fragment, Unsupported> {
        let mut children = Vec::with_capacity(fragment.children.len());
        for child in &fragment.children {
            match child {
                JSXChild::Text(text) => {
                    let value = decode_html_entities(&trim_jsx_text(&text.value));
                    if !value.is_empty() {
                        children.push(FragmentChild::Text {
                            value,
                            span: text.span,
                        });
                    }
                }
                JSXChild::ExpressionContainer(container) => {
                    let Some(expression) = container.expression.as_expression() else {
                        self.check_pragma(container)?;
                        continue;
                    };
                    self.check_expression(expression, container.span)?;
                    // Babel's `isDynamic(expr, { checkMember: true })`: tags do not count.
                    let hole = if !self.dynamic(expression)?.is_dynamic(false, true) {
                        None
                    } else if self.options.wrap_conditionals && is_condition_shape(expression) {
                        Some(Hole::Condition(self.condition(expression)?))
                    } else if is_plain_zero_arg_call(expression) {
                        Some(Hole::Callee)
                    } else {
                        Some(Hole::Thunk)
                    };
                    children.push(FragmentChild::Expression {
                        value: ExprRef(expression.node_id()),
                        span: container.span,
                        hole,
                    });
                }
                JSXChild::Element(element) => {
                    children.push(FragmentChild::Node(self.node(element, false)?));
                }
                JSXChild::Fragment(inner) => {
                    children.push(FragmentChild::Node(PlanNode::Fragment(
                        self.fragment(inner)?,
                    )));
                }
                JSXChild::Spread(spread) => {
                    self.check_expression(&spread.expression, spread.span)?;
                    children.push(FragmentChild::Spread {
                        value: ExprRef(spread.expression.node_id()),
                        span: spread.span,
                        dynamic: self.dynamic(&spread.expression)?.is_dynamic(false, false),
                    });
                }
            }
        }
        Ok(Fragment {
            span: fragment.span,
            array_span: fragment
                .children
                .first()
                .map_or(Span::new(0, 0), GetSpan::span),
            children,
        })
    }

    /// A coverage pragma (`{/* c8 ignore next */}`) moves its comment onto a children getter;
    /// that re-anchoring is not implemented.
    pub(crate) fn check_pragma(
        &self,
        container: &JSXExpressionContainer<'_>,
    ) -> Result<(), Unsupported> {
        if has_coverage_pragma(self.source, container.span) {
            Err(Unsupported::new(container.span, "coverage pragma"))
        } else {
            Ok(())
        }
    }
}

/// Whether the source at `span` holds a block comment that starts like an `istanbul`/`c8`
/// coverage pragma (a superset of legacy's `/^\s*(istanbul|c8)\s+ignore\b/`).
pub(crate) fn has_coverage_pragma(source: &str, span: Span) -> bool {
    let text = &source[span.start as usize..span.end as usize];
    text.match_indices("/*").any(|(start, _)| {
        let body = text[start + 2..].trim_start();
        ["istanbul", "c8"].iter().any(|tool| {
            body.strip_prefix(tool)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace))
        })
    })
}

/// The tag as written, for `sourceNames.components`.
fn tag_label(name: &JSXElementName<'_>) -> String {
    match name {
        JSXElementName::Identifier(identifier) => identifier.name.to_string(),
        JSXElementName::IdentifierReference(identifier) => identifier.name.to_string(),
        JSXElementName::NamespacedName(name) => {
            format!("{}:{}", name.namespace.name, name.name.name)
        }
        JSXElementName::MemberExpression(member) => member_label(member),
        JSXElementName::ThisExpression(_) => "this".to_owned(),
    }
}

fn member_label(member: &JSXMemberExpression<'_>) -> String {
    let object = match &member.object {
        JSXMemberExpressionObject::IdentifierReference(identifier) => identifier.name.to_string(),
        JSXMemberExpressionObject::MemberExpression(inner) => member_label(inner),
        JSXMemberExpressionObject::ThisExpression(_) => "this".to_owned(),
    };
    format!("{object}.{}", member.property.name)
}

/// `(() => { ... })()` with no parameters, not async and not optional: a prop getter inlines its
/// body.
pub(crate) fn is_zero_arg_arrow_call(expression: &Expression<'_>) -> bool {
    let Expression::CallExpression(call) = expression else {
        return false;
    };
    call.arguments.is_empty()
        && !call.optional
        && matches!(&call.callee, Expression::ArrowFunctionExpression(arrow)
            if arrow.params.items.is_empty() && arrow.params.rest.is_none() && !arrow.r#async)
}

/// Whether a component's fragment child lowers to one value written as it is. Legacy splits a
/// fragment child that is a zero-argument arrow call into its setup and value, assuming it built
/// that call; a source call of that shape would be split too, which is not reproduced.
fn splits_a_written_call(fragment: &Fragment) -> bool {
    match fragment.children.as_slice() {
        [FragmentChild::Node(PlanNode::Fragment(inner))] => splits_a_written_call(inner),
        [FragmentChild::Expression { hole: None, .. }] => true,
        _ => false,
    }
}
