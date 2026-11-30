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
pub(crate) use solid_semantic::show::{CallbackBody as Jsx, callback_body};
pub use solid_semantic::show::{ShowDynamics, dynamics};
use solid_semantic::{Fallback, ShowChildren, ShowFacts, ShowForm, ShowLowering};

use crate::build::{Branches, Builder, is_condition_shape};
use crate::{
    Condition, ExprRef, Fragment, FragmentChild, Hole, Insert, InsertKind, PlanExpr, RootKey,
    ShowCallbackBody, ShowTernary, Unsupported,
};

/// An identifier static evaluation reaches: through operators, template literals,
/// conditionals and literals, never into calls or members.
fn has_evaluable_identifier(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Identifier(_) => true,
        Expression::UnaryExpression(unary) => has_evaluable_identifier(&unary.argument),
        Expression::BinaryExpression(binary) => {
            has_evaluable_identifier(&binary.left) || has_evaluable_identifier(&binary.right)
        }
        Expression::LogicalExpression(logical) => {
            has_evaluable_identifier(&logical.left) || has_evaluable_identifier(&logical.right)
        }
        Expression::ConditionalExpression(conditional) => {
            has_evaluable_identifier(&conditional.test)
                || has_evaluable_identifier(&conditional.consequent)
                || has_evaluable_identifier(&conditional.alternate)
        }
        Expression::TemplateLiteral(template) => {
            template.expressions.iter().any(has_evaluable_identifier)
        }
        Expression::ParenthesizedExpression(inner) => has_evaluable_identifier(&inner.expression),
        Expression::TSAsExpression(inner) => has_evaluable_identifier(&inner.expression),
        Expression::TSSatisfiesExpression(inner) => has_evaluable_identifier(&inner.expression),
        Expression::TSNonNullExpression(inner) => has_evaluable_identifier(&inner.expression),
        _ => false,
    }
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

    /// A callback child lowered to its body. Refused: a `when` that folds or reads a binding
    /// static evaluation could see (its copies would fold where the body is lowered), a static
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
        if has_evaluable_identifier(when) || self.evaluate(when, when.span())?.is_some() {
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
