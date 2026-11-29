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
use oxc_span::GetSpan;
use solid_semantic::{
    Dynamic, Fallback, JsxFacts, ShowChildren, ShowFacts, ShowForm, ShowLowering,
};

use crate::build::{Builder, is_condition_shape};
use crate::{
    Condition, ExprRef, Fragment, FragmentChild, Hole, Insert, InsertKind, PlanExpr, RootKey,
    ShowTernary, Unsupported,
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
            Some(Dynamic {
                with_tags: true,
                without_tags: without,
                marked: false,
                has_jsx: true,
                opens_marked: false,
            })
        }
        // A callback lowers to its body, an element: opaque as a branch.
        ShowChildren::Callback => {
            add((true, false));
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
    })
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
        if lowering.children == ShowChildren::Callback {
            return Err(Unsupported::new(span, "Show callback"));
        }
        let fallback = match lowering.fallback {
            None => None,
            Some(Fallback::Expression(node)) => Some(ExprRef(node)),
            Some(Fallback::Jsx(_)) => {
                return Err(Unsupported::new(span, "Show JSX fallback attribute"));
            }
        };
        let when = attribute(element, "when").expect("a lowered Show has a when");
        self.check_expression(when, when.span())?;
        if let Some(fallback) = attribute(element, "fallback") {
            self.check_expression(fallback, fallback.span())?;
        }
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
                body: (lowering.children == ShowChildren::Jsx).then_some(RootKey::ShowBody {
                    show: element.node_id(),
                }),
                fallback,
            },
            dynamics,
        ))
    }

    /// Babel's `transformCondition` on the ternary: the test memoized when a branch is dynamic.
    fn show_condition(
        &self,
        element: &JSXElement<'_>,
        dynamics: &ShowDynamics,
    ) -> Result<Condition, Unsupported> {
        let when = attribute(element, "when").expect("a lowered Show has a when");
        let fallback = attribute(element, "fallback");
        let fallback_dynamic = match fallback {
            Some(fallback) => self.dynamic(fallback)?.is_dynamic(true, true),
            None => false,
        };
        let branch_dynamic = dynamics.body.is_some() || fallback_dynamic;
        if !branch_dynamic || !self.dynamic(when)?.is_dynamic(false, false) {
            return Ok(Condition::Unchanged);
        }
        let alternate = match fallback {
            Some(fallback) if is_condition_shape(fallback) => {
                Some(Box::new(self.condition(fallback)?))
            }
            _ => None,
        };
        Ok(Condition::Ternary {
            booleanize: !crate::build::is_boolean_expression(when),
            consequent: None,
            alternate,
        })
    }

    /// The hole of a `<Show>` lowered as a native element's child (`{ternary}`).
    pub(crate) fn show_insert(
        &self,
        element: &JSXElement<'_>,
        lowering: &ShowLowering,
        follows_expression: bool,
    ) -> Result<Insert, Unsupported> {
        if lowering.form != ShowForm::Container {
            return Err(Unsupported::new(
                element.span,
                "Show in an unexpected position",
            ));
        }
        let (ternary, dynamics) = self.show_ternary(element, lowering)?;
        let dynamic = dynamics.ternary.is_dynamic(false, true);
        let hole = if !dynamic {
            Hole::Raw
        } else if self.options.wrap_conditionals {
            Hole::Condition(self.show_condition(element, &dynamics)?)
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
            Some(Hole::Condition(self.show_condition(element, &dynamics)?))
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

    /// The consequent's fragment, `<>children</>`.
    pub(crate) fn show_body(&self, element: &JSXElement<'_>) -> Result<Fragment, Unsupported> {
        self.fragment_of(&element.children, element.span)
    }
}
