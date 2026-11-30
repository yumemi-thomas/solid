//! `<Show>` lowering as plan decisions: legacy rewrites a `<Show>` into
//! `when ? <>children</> : fallback` before the transform (`shared/lower_show.rs`); the plan
//! decides what that ternary means where it stands, on the untouched tree.
//!
//! The ternary is a [`ShowTernary`] (`PlanExpr::Show`, or a fragment's [`FragmentChild::Show`]);
//! its consequent fragment is the root [`RootKey::ShowBody`], nested in the root that holds the
//! `<Show>`, planned from the element's children. Which `<Show>` lowers, and in which form, is
//! `solid_semantic::show`'s fact. The classification of the nodes the rewrite produces (the
//! ternary, the fragments, `void 0`) comes from the facts of the parts ([`ShowDynamics`]).

use oxc_ast::ast::*;
use oxc_span::{GetSpan, Span};
use solid_semantic::{
    Dynamic, Fallback, JsxFacts, ShowChildren, ShowFacts, ShowForm, ShowLowering,
};

use crate::build::{Branches, Builder, is_condition_shape};
use crate::{
    Condition, ExprRef, Fragment, FragmentChild, Hole, Insert, InsertKind, PlanExpr, RootKey,
    ShowCallbackBody, ShowTernary, Unsupported,
};

/// How the nodes `lowerShow` produces for one `<Show>` classify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShowDynamics {
    /// The ternary.
    pub ternary: Dynamic,
    /// `<>children</>`, the consequent.
    pub body: Option<Dynamic>,
    /// `<>{ternary}</>`, around the ternary in the fragment and expression forms.
    pub wrapper: Option<Dynamic>,
    /// The consequent reads something reactive, tags checked (what decides the memo).
    pub consequent: bool,
}

/// The classification of a lowered `<Show>`'s generated nodes, from the facts of its parts:
/// what legacy answers about the nodes it built. `None` when a part is unclassified.
pub fn dynamics(
    jsx: &JsxFacts,
    element: &JSXElement<'_>,
    lowering: &ShowLowering,
) -> Option<ShowDynamics> {
    let mut with_tags = false;
    let mut without_tags = false;
    let mut add = |(with, without): (bool, bool)| {
        with_tags |= with;
        without_tags |= without;
    };
    add(contribution(jsx, attribute(element, "when")?)?);
    if let Some(fallback) = lowering.fallback {
        add(match fallback {
            Fallback::Expression(_) => contribution(jsx, attribute(element, "fallback")?)?,
            // A nested element is opaque.
            Fallback::Jsx(_) => (true, false),
        });
    }
    let mut consequent = false;
    let body = match lowering.children {
        ShowChildren::Jsx => {
            // Asked about directly, a fragment with children is dynamic with tags checked;
            // without, its children decide (a nested element or fragment contributes nothing).
            let mut without = false;
            for child in &element.children {
                without |= match child {
                    JSXChild::ExpressionContainer(container) => {
                        jsx.get(container.node_id())?.without_tags
                    }
                    JSXChild::Spread(spread) => jsx.get(spread.node_id())?.without_tags,
                    JSXChild::Text(_) | JSXChild::Element(_) | JSXChild::Fragment(_) => false,
                };
            }
            // As the ternary's branch it is opaque.
            add((true, false));
            consequent = true;
            Some(Dynamic {
                with_tags: true,
                without_tags: without,
                marked: false,
                has_jsx: true,
                opens_marked: false,
            })
        }
        // A callback lowers to its body, an element or fragment: opaque as a branch.
        ShowChildren::Callback => {
            let node = match callback_body(element)? {
                Jsx::Element(body) => {
                    add((true, false));
                    body.node_id()
                }
                Jsx::Fragment(body) => {
                    add((!body.children.is_empty(), false));
                    body.node_id()
                }
            };
            consequent = jsx.get(node)?.with_tags;
            None
        }
        ShowChildren::Empty => None,
    };
    let ternary = Dynamic {
        with_tags,
        without_tags,
        marked: false,
        has_jsx: true,
        opens_marked: false,
    };
    let wrapper = (lowering.form != ShowForm::Container).then_some(Dynamic {
        with_tags: true,
        without_tags,
        marked: false,
        has_jsx: true,
        opens_marked: false,
    });
    Some(ShowDynamics {
        ternary,
        body,
        wrapper,
        consequent,
    })
}

/// A callback child's body.
#[derive(Clone, Copy)]
pub(crate) enum Jsx<'b, 'a> {
    Element(&'b JSXElement<'a>),
    Fragment(&'b JSXFragment<'a>),
}

/// The body of a `<Show>`'s callback child, through parentheses and TypeScript wrappers.
pub(crate) fn callback_body<'b, 'a>(element: &'b JSXElement<'a>) -> Option<Jsx<'b, 'a>> {
    let arrow = element.children.iter().find_map(|child| match child {
        JSXChild::ExpressionContainer(container) => {
            match container.expression.as_expression()?.without_parentheses() {
                Expression::ArrowFunctionExpression(arrow) => Some(arrow),
                expression => match unwrap(expression) {
                    Expression::ArrowFunctionExpression(arrow) => Some(arrow),
                    _ => None,
                },
            }
        }
        _ => None,
    })?;
    match unwrap(arrow.get_expression()?) {
        Expression::JSXElement(element) => Some(Jsx::Element(element)),
        Expression::JSXFragment(fragment) => Some(Jsx::Fragment(fragment)),
        _ => None,
    }
}

fn unwrap<'b, 'a>(mut expression: &'b Expression<'a>) -> &'b Expression<'a> {
    loop {
        expression = match expression {
            Expression::ParenthesizedExpression(inner) => &inner.expression,
            Expression::TSAsExpression(inner) => &inner.expression,
            Expression::TSSatisfiesExpression(inner) => &inner.expression,
            Expression::TSNonNullExpression(inner) => &inner.expression,
            _ => return expression,
        }
    }
}

/// What an expression contributes to the classification of the node holding it: its own
/// answer, except that nested JSX is opaque and a member is dynamic even off a namespace
/// import (static only when asked about directly).
fn contribution(jsx: &JsxFacts, expression: &Expression<'_>) -> Option<(bool, bool)> {
    Some(match expression {
        Expression::JSXElement(_) => (true, false),
        Expression::JSXFragment(fragment) => (!fragment.children.is_empty(), false),
        Expression::StaticMemberExpression(_)
        | Expression::ComputedMemberExpression(_)
        | Expression::PrivateFieldExpression(_) => (true, true),
        _ => {
            let dynamic = jsx.get(expression.node_id())?;
            (dynamic.with_tags, dynamic.without_tags)
        }
    })
}

/// The identifiers static evaluation reaches: through operators, template literals,
/// conditionals and literals, never into calls or members.
fn evaluable_identifiers<'b, 'a>(
    expression: &'b Expression<'a>,
    found: &mut Vec<&'b IdentifierReference<'a>>,
) {
    match expression {
        Expression::Identifier(identifier) => found.push(identifier),
        Expression::UnaryExpression(unary) => evaluable_identifiers(&unary.argument, found),
        Expression::BinaryExpression(binary) => {
            evaluable_identifiers(&binary.left, found);
            evaluable_identifiers(&binary.right, found);
        }
        Expression::LogicalExpression(logical) => {
            evaluable_identifiers(&logical.left, found);
            evaluable_identifiers(&logical.right, found);
        }
        Expression::ConditionalExpression(conditional) => {
            evaluable_identifiers(&conditional.test, found);
            evaluable_identifiers(&conditional.consequent, found);
            evaluable_identifiers(&conditional.alternate, found);
        }
        Expression::TemplateLiteral(template) => {
            for expression in &template.expressions {
                evaluable_identifiers(expression, found);
            }
        }
        Expression::ParenthesizedExpression(inner) => {
            evaluable_identifiers(&inner.expression, found)
        }
        Expression::TSAsExpression(inner) => evaluable_identifiers(&inner.expression, found),
        Expression::TSSatisfiesExpression(inner) => evaluable_identifiers(&inner.expression, found),
        Expression::TSNonNullExpression(inner) => evaluable_identifiers(&inner.expression, found),
        _ => {}
    }
}

/// Whether anything in `node` declares a binding named `name` (a parameter, a declaration, a
/// catch clause), which a copy of `when` written there would read instead.
fn declares(callback: &Expression<'_>, name: &str) -> bool {
    struct Find<'n> {
        name: &'n str,
        found: bool,
    }
    impl<'a> oxc_ast_visit::Visit<'a> for Find<'_> {
        fn visit_binding_identifier(&mut self, identifier: &BindingIdentifier<'a>) {
            if identifier.name == self.name {
                self.found = true;
            }
        }
    }
    let mut find = Find { name, found: false };
    oxc_ast_visit::Visit::visit_expression(&mut find, callback);
    find.found
}

/// The expression of attribute `name`.
fn attribute<'b, 'a>(element: &'b JSXElement<'a>, name: &str) -> Option<&'b Expression<'a>> {
    element.opening_element.attributes.iter().find_map(|item| {
        let JSXAttributeItem::Attribute(attribute) = item else {
            return None;
        };
        match (&attribute.name, &attribute.value) {
            (
                JSXAttributeName::Identifier(identifier),
                Some(JSXAttributeValue::ExpressionContainer(container)),
            ) if identifier.name == name => container.expression.as_expression(),
            _ => None,
        }
    })
}

impl Builder<'_, '_> {
    /// How `lowerShow` rewrites `element`, if it does.
    pub(crate) fn lowered_show(&self, element: &JSXElement<'_>) -> Option<&ShowLowering> {
        self.shows
            .and_then(|shows: &ShowFacts| shows.get(element.node_id()))
    }

    /// The ternary a lowered `<Show>` becomes, and how it classifies.
    fn show_ternary(
        &self,
        element: &JSXElement<'_>,
        lowering: &ShowLowering,
    ) -> Result<(ShowTernary, ShowDynamics), Unsupported> {
        let span = element.span;
        let callback = match lowering.children {
            ShowChildren::Callback => Some(self.show_callback(element, lowering)?),
            ShowChildren::Jsx | ShowChildren::Empty => None,
        };
        let fallback = match lowering.fallback {
            None => None,
            Some(Fallback::Expression(node)) => Some(ExprRef(node)),
            Some(Fallback::Jsx(_)) => {
                return Err(Unsupported::new(span, "Show JSX fallback attribute"));
            }
        };
        let unclassified = || Unsupported::new(span, "unclassified expression");
        let dynamics = dynamics(self.jsx, element, lowering).ok_or_else(unclassified)?;
        // A static marker before the element would mark the ternary too.
        if self.jsx.get(element.node_id()).is_some_and(|d| d.marked) {
            return Err(Unsupported::new(span, "static marker on a Show"));
        }
        Ok((
            ShowTernary {
                show: element.node_id(),
                span,
                when: ExprRef(lowering.when),
                body: match lowering.children {
                    ShowChildren::Jsx => Some(RootKey::ShowBody {
                        show: element.node_id(),
                    }),
                    ShowChildren::Callback => Some(RootKey::ShowCallbackBody {
                        show: element.node_id(),
                    }),
                    ShowChildren::Empty => None,
                },
                fallback,
                callback,
            },
            dynamics,
        ))
    }

    /// Whether every identifier static evaluation reaches in `when` reads a binding that folds
    /// to nothing (no constant value, no boolean flag) and that the callback does not shadow:
    /// its copies in the body then fold nowhere, wherever legacy evaluates them.
    fn inert_when(
        &self,
        element: &JSXElement<'_>,
        when: &Expression<'_>,
    ) -> Result<bool, Unsupported> {
        let mut identifiers = Vec::new();
        evaluable_identifiers(when, &mut identifiers);
        if identifiers.is_empty() {
            return Ok(true);
        }
        let Some(callback) = element.children.iter().find_map(|child| match child {
            JSXChild::ExpressionContainer(container) => {
                container.expression.as_expression().filter(|expression| {
                    matches!(
                        expression.without_parentheses(),
                        Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)
                    )
                })
            }
            _ => None,
        }) else {
            return Ok(false);
        };
        for identifier in identifiers {
            // An unbound name may be a module constant legacy folds.
            let Some(binding) = self.binding(identifier)? else {
                return Ok(false);
            };
            if binding.value.is_some()
                || binding.flag.is_some()
                || declares(callback, &identifier.name)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// A callback child lowered to its body. Refused: a `when` that folds or reads a binding
    /// static evaluation could fold or the callback shadows (its copies would fold where the
    /// body is lowered), a static
    /// marker before `when` or the body, a bare read of the parameter anywhere but as a component prop's
    /// value, and a `u()` whose shape decides
    /// something unless `when` has the same shape (a getter call).
    fn show_callback(
        &self,
        element: &JSXElement<'_>,
        lowering: &ShowLowering,
    ) -> Result<ShowCallbackBody, Unsupported> {
        let span = element.span;
        let callback = self
            .shows
            .and_then(|shows| shows.callback(element.node_id()))
            .expect("a lowered callback");
        let when = attribute(element, "when").expect("a lowered Show has a when");
        if !callback.bare_props {
            return Err(Unsupported::new(
                span,
                "Show callback reading its parameter bare",
            ));
        }
        if self.evaluate(when, when.span())?.is_some() || !self.inert_when(element, when)? {
            return Err(Unsupported::new(span, "Show callback with a static when"));
        }
        if self
            .jsx
            .get(lowering.when)
            .is_some_and(|dynamic| dynamic.marked)
        {
            return Err(Unsupported::new(span, "Show callback with a marked when"));
        }
        // Legacy reads the marker before the body as the consequent's.
        if self
            .jsx
            .get(callback.body)
            .is_some_and(|dynamic| dynamic.marked)
        {
            return Err(Unsupported::new(span, "Show callback with a marked body"));
        }
        let call_shaped = matches!(when, Expression::CallExpression(call)
            if call.arguments.is_empty() && matches!(call.callee, Expression::Identifier(_)));
        if !call_shaped && !callback.neutral {
            return Err(Unsupported::new(span, "Show callback reading when's shape"));
        }
        Ok(ShowCallbackBody {
            callback: ExprRef(callback.container),
            calls: callback.calls.clone(),
            bare: callback.bare.clone(),
        })
    }

    /// Babel's `transformCondition` on the ternary: the test memoized when a branch is dynamic,
    /// each branch read as `branches` says (the universal transform lowers a native element's
    /// hole before it decides).
    fn show_condition(
        &self,
        element: &JSXElement<'_>,
        lowering: &ShowLowering,
        dynamics: &ShowDynamics,
        branches: Branches,
    ) -> Result<Condition, Unsupported> {
        let when = attribute(element, "when").expect("a lowered Show has a when");
        let fallback = attribute(element, "fallback");
        let fallback_dynamic = match fallback {
            Some(fallback) => self.branch_dynamic(fallback, branches)?,
            None => false,
        };
        let consequent = match (branches, lowering.children) {
            (Branches::Source, _) => dynamics.consequent,
            // The consequent's fragment, as `lower_fragment` leaves it.
            (Branches::Lowered, ShowChildren::Jsx) => {
                self.lowered_children_dynamic(&element.children, false)?
            }
            (Branches::Lowered, ShowChildren::Callback) => match callback_body(element) {
                Some(Jsx::Fragment(body)) => {
                    self.lowered_children_dynamic(&body.children, false)?
                }
                Some(Jsx::Element(_)) | None => true,
            },
            (Branches::Lowered, ShowChildren::Empty) => false,
        };
        let branch_dynamic = consequent || fallback_dynamic;
        if !branch_dynamic || !self.test_dynamic(when, branches)? {
            return Ok(Condition::Unchanged);
        }
        let alternate = match fallback {
            Some(fallback) if is_condition_shape(fallback) => {
                Some(Box::new(self.condition_on(fallback, branches)?))
            }
            _ => None,
        };
        Ok(Condition::Ternary {
            booleanize: !crate::build::is_boolean_expression(when),
            consequent: None,
            alternate,
        })
    }

    /// The hole of a `<Show>` lowered as a native element's child (`{ternary}`; `universal`:
    /// the universal renderer's element).
    pub(crate) fn show_insert(
        &self,
        element: &JSXElement<'_>,
        lowering: &ShowLowering,
        follows_expression: bool,
        universal: bool,
    ) -> Result<Insert, Unsupported> {
        if lowering.form != ShowForm::Container {
            return Err(Unsupported::new(
                element.span,
                "Show in an unexpected position",
            ));
        }
        let (ternary, dynamics) = self.show_ternary(element, lowering)?;
        // `when ? <>children</> : fallback`, `void 0` for a missing part.
        let renders_nodes = ternary.body.is_some()
            || attribute(element, "fallback").is_some_and(crate::build::renders_nodes);
        let dynamic = dynamics.ternary.is_dynamic(false, true);
        let hole = if !dynamic {
            Hole::Raw
        } else if self.options.wrap_conditionals {
            let branches = if universal {
                Branches::Lowered
            } else {
                Branches::Source
            };
            Hole::Condition(self.show_condition(element, lowering, &dynamics, branches)?)
        } else {
            Hole::Thunk
        };
        Ok(Insert {
            value: PlanExpr::Show(Box::new(ternary)),
            kind: if dynamic {
                InsertKind::Dynamic
            } else {
                InsertKind::Once
            },
            span: element.span,
            folded: None,
            literal: false,
            follows_expression,
            spread: false,
            function: false,
            bare_function: false,
            renders_nodes,
            hole,
        })
    }

    /// The fragment child a `<Show>` lowers to (`{ternary}`).
    fn show_child(
        &self,
        element: &JSXElement<'_>,
        lowering: &ShowLowering,
    ) -> Result<FragmentChild, Unsupported> {
        let (ternary, dynamics) = self.show_ternary(element, lowering)?;
        let hole = if !dynamics.ternary.is_dynamic(false, true) {
            None
        } else if self.options.wrap_conditionals {
            Some(Hole::Condition(self.show_condition(
                element,
                lowering,
                &dynamics,
                Branches::Source,
            )?))
        } else {
            Some(Hole::Thunk)
        };
        Ok(FragmentChild::Show {
            ternary,
            span: element.span,
            hole,
        })
    }

    /// A `<Show>` in a fragment's children: its ternary, or `<>{ternary}</>` as a component's
    /// sole child.
    pub(crate) fn show_fragment_child(
        &self,
        element: &JSXElement<'_>,
        lowering: &ShowLowering,
    ) -> Result<FragmentChild, Unsupported> {
        match lowering.form {
            ShowForm::Container => self.show_child(element, lowering),
            ShowForm::Fragment => Ok(FragmentChild::Node(crate::PlanNode::Fragment(
                self.show_wrapper(element, lowering)?,
            ))),
            ShowForm::Expression => Err(Unsupported::new(
                element.span,
                "Show in an unexpected position",
            )),
        }
    }

    /// `<>{ternary}</>`: a `<Show>` as a component's sole child or as an expression.
    pub(crate) fn show_wrapper(
        &self,
        element: &JSXElement<'_>,
        lowering: &ShowLowering,
    ) -> Result<Fragment, Unsupported> {
        let span = element.span;
        Ok(Fragment {
            span,
            array_span: span,
            children: vec![self.show_child(element, lowering)?],
        })
    }

    /// The consequent of a callback child: its body, planned as a root.
    pub(crate) fn show_callback_body(
        &self,
        element: &JSXElement<'_>,
    ) -> Result<(crate::PlanNode, Span), Unsupported> {
        match callback_body(element)
            .ok_or_else(|| Unsupported::new(element.span, "Show callback"))?
        {
            // A callback body lowered inline would capture its own `this` tag.
            Jsx::Element(body)
                if self.options.universal
                    && self.owns_this()
                    && crate::build::tag_this(&body.opening_element.name).is_some() =>
            {
                Err(Unsupported::new(
                    body.span,
                    "this as a nested root's own tag",
                ))
            }
            Jsx::Element(body) => Ok((self.root_plan(body)?, body.span)),
            Jsx::Fragment(body) => Ok((
                crate::PlanNode::Fragment(self.fragment(body, false)?),
                body.span,
            )),
        }
    }

    /// The consequent's fragment, `<>children</>`.
    pub(crate) fn show_body(&self, element: &JSXElement<'_>) -> Result<Fragment, Unsupported> {
        self.fragment_of(&element.children, element.span, false)
    }
}
