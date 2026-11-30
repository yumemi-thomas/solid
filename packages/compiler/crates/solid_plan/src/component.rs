//! The plans of components and fragments: what legacy's `shared/component*.rs`, `refs.rs` and
//! `fragment.rs` decide from the untouched tree.

use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use oxc_span::{GetSpan, Span};
use solid_semantic::Shadowing;

use crate::build::{Builder, is_condition_shape, is_plain_zero_arg_call};
use crate::text::{decode_html_entities, decode_jsx_attribute_entities, trim_jsx_text};
use crate::{
    Callee, Component, ComponentChild, ComponentRef, ExprRef, Fragment, FragmentChild, Hole,
    PlanNode, PropEntry, PropForm, Unsupported,
};

/// Babel's `isComponent` on a tag: a capitalized, `_` or `$` initial, a member expression or
/// `this`.
pub fn is_component_tag(name: &JSXElementName<'_>) -> bool {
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

/// The member of a component ref `a?.b`, or `a?.b!` (oxc keeps the `!` inside the chain): the
/// one optional chain with an assignment, `!!a && (a.b = r$)`.
pub fn guarded_ref_member<'b, 'a>(
    chain: &'b ChainExpression<'a>,
) -> Option<&'b oxc_allocator::Box<'a, StaticMemberExpression<'a>>> {
    let mut expression = match &chain.expression {
        ChainElement::StaticMemberExpression(member) => return guarded(member),
        ChainElement::TSNonNullExpression(inner) => &inner.expression,
        _ => return None,
    };
    loop {
        expression = match expression {
            Expression::TSNonNullExpression(inner) => &inner.expression,
            Expression::StaticMemberExpression(member) => return guarded(member),
            _ => return None,
        };
    }
}

fn guarded<'b, 'a>(
    member: &'b oxc_allocator::Box<'a, StaticMemberExpression<'a>>,
) -> Option<&'b oxc_allocator::Box<'a, StaticMemberExpression<'a>>> {
    (member.optional && matches!(member.object, Expression::Identifier(_))).then_some(member)
}

impl Builder<'_, '_> {
    /// An element of either kind; `in_dom` when the nearest native element around it in its
    /// root is the DOM renderer's (the components and fragments in between are then the DOM
    /// transform's).
    pub(crate) fn node(
        &self,
        element: &JSXElement<'_>,
        root: bool,
        in_dom: bool,
    ) -> Result<PlanNode, Unsupported> {
        if is_component_tag(&element.opening_element.name) {
            self.component(element, root, in_dom)
                .map(PlanNode::Component)
        } else {
            self.element(element).map(PlanNode::Element)
        }
    }

    /// A component's or fragment's element child: under a DOM element, the DOM transform
    /// leaves a universal element raw, for the universal transform to lower later as a root.
    fn child_node(&self, element: &JSXElement<'_>, in_dom: bool) -> Result<PlanNode, Unsupported> {
        if in_dom
            && let Some(tag) = crate::build::native_tag(&element.opening_element.name)
            && self.options.universal_tag(&tag)
        {
            return Ok(PlanNode::Foreign(element.node_id()));
        }
        self.node(element, false, in_dom)
    }

    fn component(
        &self,
        element: &JSXElement<'_>,
        root: bool,
        in_dom: bool,
    ) -> Result<Component, Unsupported> {
        let opening = &element.opening_element;
        let callee = self.callee(&opening.name, root)?;
        let mut props = Vec::with_capacity(opening.attributes.len() + 1);
        for item in &opening.attributes {
            let attribute = match item {
                JSXAttributeItem::Attribute(attribute) => attribute,
                JSXAttributeItem::SpreadAttribute(spread) => {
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
        let children = self.component_children(&element.children, in_dom)?;
        Ok(Component {
            node: element.node_id(),
            span: element.span,
            opening_span: opening.span,
            callee,
            label: tag_label(&opening.name),
            props,
            children,
            children_pragma: self.plans.coverage.getter_span(element),
            children_span: element
                .children
                .first()
                .map_or(Span::new(0, 0), GetSpan::span),
            several_children: filtered_children(&element.children) > 1,
        })
    }

    /// The callee of a component tag.
    fn callee(&self, name: &JSXElementName<'_>, root: bool) -> Result<Callee, Unsupported> {
        match name {
            JSXElementName::IdentifierReference(identifier) => {
                let name = identifier.name.as_str();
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
            JSXElementName::ThisExpression(this) => self.this_callee(this, root),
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
            JSXMemberExpressionObject::ThisExpression(this) => self.this_callee(this, root)?,
        };
        Ok(Callee::Member {
            object: Box::new(object),
            property: member.property.name.to_string(),
            span: member.span,
        })
    }

    /// `this` stays as written only in the root's own tag; elsewhere it is captured.
    fn this_callee(&self, this: &ThisExpression, root: bool) -> Result<Callee, Unsupported> {
        Ok(if root {
            Callee::This {
                node: this.node_id(),
                span: this.span,
            }
        } else {
            Callee::CapturedThis {
                node: this.node_id(),
                span: this.span,
            }
        })
    }

    /// One attribute of a component, or `None` for a `ref` whose target the transform drops.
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
            // A `ref` without an expression is no ref target, written as it is (the DOM's ref
            // protocol drops it).
            None => Some(PropEntry::Bare { name, span }),
            Some(JSXAttributeValue::StringLiteral(literal)) => {
                let text = crate::build::jsx_string(literal)?;
                Some(PropEntry::Text {
                    name,
                    span,
                    value: decode_jsx_attribute_entities(text),
                    value_span: literal.span,
                })
            }
            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                let Some(expression) = container.expression.as_expression() else {
                    return Err(Unsupported::internal(
                        container.span,
                        "empty attribute container",
                    ));
                };
                if is_ref {
                    let mut entry = self.component_ref(expression, span)?;
                    // An assignable target is read twice (its value, then the assignment): one
                    // holding JSX has its object and key evaluated once, into temps.
                    if let Some(PropEntry::Ref { kind, .. }) = &mut entry
                        && *kind == ComponentRef::Assignable
                        && crate::build::contains_jsx(|find| find.visit_expression(expression))
                    {
                        *kind = ComponentRef::AssignableOnce {
                            computed: crate::build::computed_target(expression),
                        };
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
                // An invariant: `solid_syntax::normalize_jsx_attribute_values` wraps them.
                return Err(Unsupported::internal(
                    span,
                    "JSX attribute value not normalized",
                ));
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
            // `this` cannot be assigned, and may not be callable: applied when it is.
            Expression::CallExpression(_) | Expression::ThisExpression(_) => ComponentRef::Call,
            // oxc keeps `a?.b` in a chain, so a member outside one is never optional.
            Expression::StaticMemberExpression(_) => ComponentRef::Assignable,
            Expression::ComputedMemberExpression(member) if !member.optional => {
                ComponentRef::Assignable
            }
            // `a?.b`: `!!a && (a.b = r$)`.
            Expression::ChainExpression(chain) if guarded_ref_member(chain).is_some() => {
                ComponentRef::Assignable
            }
            // No assignment fallback exists: the protocol drops the prop (`a ? b : c`). Any
            // other optional chain does not get here: it is the precheck's compile error
            // (`solid/ref-optional-target`).
            _ => ComponentRef::Dropped,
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
        in_dom: bool,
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
                        continue;
                    };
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
                JSXChild::Element(element) => match self.lowered_show(element) {
                    Some(lowering) if lowering.form == solid_semantic::ShowForm::Fragment => {
                        planned.push(ComponentChild::Node(PlanNode::Fragment(
                            self.show_wrapper(element, lowering)?,
                        )));
                    }
                    Some(_) => {
                        return Err(Unsupported::internal(
                            element.span,
                            "Show in an unexpected position",
                        ));
                    }
                    None => planned.push(ComponentChild::Node(self.child_node(element, in_dom)?)),
                },
                JSXChild::Fragment(source) => {
                    let fragment = self.fragment(source, in_dom)?;
                    if splits_a_written_call(&fragment) && writes_an_arrow_call(source) {
                        return Err(Unsupported::new(
                            fragment.span,
                            "fragment of a called arrow",
                        ));
                    }
                    planned.push(ComponentChild::Node(PlanNode::Fragment(fragment)));
                }
                JSXChild::Spread(spread) => {
                    planned.push(ComponentChild::Spread {
                        value: ExprRef(spread.expression.node_id()),
                        span: spread.span,
                        dynamic: self.dynamic(&spread.expression)?.is_dynamic(false, false),
                    });
                }
            }
        }
        Ok(planned)
    }

    /// `fragment.rs`: a fragment's children (`in_dom` as [`Builder::node`] takes it).
    pub(crate) fn fragment(
        &self,
        fragment: &JSXFragment<'_>,
        in_dom: bool,
    ) -> Result<Fragment, Unsupported> {
        self.fragment_of(&fragment.children, fragment.span, in_dom)
    }

    /// A fragment of `children`, spanned `span` (a source fragment, or the one `lowerShow`
    /// makes of a `<Show>`'s children).
    pub(crate) fn fragment_of(
        &self,
        source: &[JSXChild<'_>],
        span: Span,
        in_dom: bool,
    ) -> Result<Fragment, Unsupported> {
        let mut children = Vec::with_capacity(source.len());
        for child in source {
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
                        continue;
                    };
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
                JSXChild::Element(element) => match self.lowered_show(element) {
                    Some(lowering) => children.push(self.show_fragment_child(element, lowering)?),
                    None => children.push(FragmentChild::Node(self.child_node(element, in_dom)?)),
                },
                JSXChild::Fragment(inner) => {
                    children.push(FragmentChild::Node(PlanNode::Fragment(
                        self.fragment(inner, in_dom)?,
                    )));
                }
                JSXChild::Spread(spread) => {
                    children.push(FragmentChild::Spread {
                        value: ExprRef(spread.expression.node_id()),
                        span: spread.span,
                        dynamic: self.dynamic(&spread.expression)?.is_dynamic(false, false),
                    });
                }
            }
        }
        Ok(Fragment { span, children })
    }
}

/// How many children Babel's `filterChildren` keeps: all but empty containers and text that
/// starts with a line break and is all whitespace.
fn filtered_children(children: &[JSXChild<'_>]) -> usize {
    children
        .iter()
        .filter(|child| match child {
            JSXChild::Text(text) => {
                let raw = text.value.as_str();
                !(matches!(raw.chars().next(), Some('\r' | '\n'))
                    && raw.chars().all(char::is_whitespace))
            }
            JSXChild::ExpressionContainer(container) => {
                !matches!(container.expression, JSXExpression::EmptyExpression(_))
            }
            JSXChild::Element(_) | JSXChild::Fragment(_) | JSXChild::Spread(_) => true,
        })
        .count()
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

/// Whether a fragment's one significant child is a written zero-argument arrow call (through
/// nested fragments): legacy splits it as if it had built that call.
fn writes_an_arrow_call(fragment: &JSXFragment<'_>) -> bool {
    let mut significant = fragment.children.iter().filter(|child| match child {
        JSXChild::Text(text) => !trim_jsx_text(&text.value).is_empty(),
        JSXChild::ExpressionContainer(container) => {
            !matches!(container.expression, JSXExpression::EmptyExpression(_))
        }
        JSXChild::Element(_) | JSXChild::Fragment(_) | JSXChild::Spread(_) => true,
    });
    match (significant.next(), significant.next()) {
        (Some(JSXChild::ExpressionContainer(container)), None) => container
            .expression
            .as_expression()
            .is_some_and(is_zero_arg_arrow_call),
        (Some(JSXChild::Fragment(inner)), None) => writes_an_arrow_call(inner),
        _ => false,
    }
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
