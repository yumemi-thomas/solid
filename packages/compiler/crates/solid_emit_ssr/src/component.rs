//! Lays out component calls and fragments: the helpers and built-ins they import, the `_ref$`
//! names of their refs, and the layouts of the elements, components and fragments they lower in
//! place, in the order legacy allocates them (callee, props in source order, then children).

use solid_plan::{
    Callee, Component, ComponentChild, ComponentRef, Fragment, FragmentChild, Hole, PlanNode,
    PropEntry, PropForm, Unsupported,
};

use crate::lower::Lowering;
use crate::{ComponentLayout, FragmentLayout, HELPERS, Label, NodeLayout, Refusal};

impl<'p> Lowering<'_, '_, '_, '_, 'p> {
    /// A node lowered in place: an element as its own template, a component, a fragment.
    pub(crate) fn node(&mut self, node: &'p PlanNode) -> Result<NodeLayout<'p>, Refusal> {
        match node {
            PlanNode::Element(element) => self.in_place(element, true, false),
            PlanNode::Component(component) => self.component(component).map(NodeLayout::Component),
            PlanNode::Fragment(fragment) => self.fragment(fragment).map(NodeLayout::Fragment),
            PlanNode::Text { .. } | PlanNode::Insert(_) | PlanNode::Foreign(_) => {
                unreachable!("not lowered in place")
            }
        }
    }

    pub(crate) fn component(
        &mut self,
        component: &'p Component,
    ) -> Result<ComponentLayout<'p>, Refusal> {
        let options = self.emitter.options;
        match &component.callee {
            Callee::BuiltIn(name) => {
                // Built-ins print after every helper, in the order they are first used.
                let module = options.module_name;
                self.imports
                    .request(HELPERS.len() as u32, module, name, &format!("_${name}"));
            }
            Callee::Identifier(_)
            | Callee::Member { .. }
            | Callee::This { .. }
            | Callee::CapturedThis { .. } => {}
        }
        let mut ref_ids = Vec::new();
        for prop in &component.props {
            match prop {
                // A ref Babel drops is never written, nor the roots in it.
                PropEntry::Ref {
                    value,
                    kind: ComponentRef::Dropped,
                    ..
                } => self.drop_source(value.0),
                PropEntry::Value {
                    form: PropForm::Condition(_),
                    ..
                } => self.request_memo(),
                PropEntry::Ref {
                    kind: ComponentRef::Call | ComponentRef::Assignable,
                    ..
                } => {
                    self.request("applyRef");
                    ref_ids.push(self.names.fresh("_ref$"));
                }
                // `_ref$`, then the target's temps.
                PropEntry::Ref {
                    kind: ComponentRef::AssignableOnce { computed },
                    ..
                } => {
                    self.request("applyRef");
                    ref_ids.push(self.names.fresh("_ref$"));
                    ref_ids.extend(solid_props::target_temp_ids(*computed, |base| {
                        self.names.fresh(base)
                    }));
                }
                PropEntry::Bare { .. }
                | PropEntry::Text { .. }
                | PropEntry::Value { .. }
                | PropEntry::Spread { .. }
                | PropEntry::Ref { .. } => {}
            }
        }
        // Babel wraps a dynamic child by the children `filterChildren` keeps.
        let wrap = component.several_children;
        // Without the memo helper, the getter of one wrapped child takes the body of any call
        // whose first argument is a function, which the shape does not tell.
        if wrap
            && options.memo_wrapper.is_none()
            && matches!(
                component.children.as_slice(),
                [ComponentChild::Expression { dynamic: true, .. }
                    | ComponentChild::Spread { dynamic: true, .. }]
            )
        {
            return Err(Unsupported::new(component.span, "SSR one child without a memo").into());
        }
        let mut children = Vec::new();
        for child in &component.children {
            match child {
                ComponentChild::Expression {
                    dynamic, condition, ..
                } => {
                    if condition.is_some() {
                        self.request_memo();
                    }
                    if wrap && *dynamic {
                        self.request_memo();
                    }
                }
                ComponentChild::Spread { dynamic, .. } => {
                    if wrap && *dynamic {
                        self.request_memo();
                    }
                }
                ComponentChild::Node(node) => children.push(self.node(node)?),
                ComponentChild::Text { .. } => {}
            }
        }
        let (objects, forced) = props_objects(component);
        let merge = objects > 1 || forced;
        if merge {
            self.request("mergeProps");
        }
        let label = options.component_names.then(|| {
            self.request("createComponent");
            Label {
                name: component.label.clone(),
                loc: options.location_base.map(|base| {
                    let (line, column) = solid_kernel::location::line_column(
                        self.source,
                        component.opening_span.start,
                    );
                    format!("{base}:{line}:{}", column + 1)
                }),
            }
        });
        Ok(ComponentLayout {
            plan: component,
            ref_ids,
            children,
            label,
            merge,
            memo: options.memo_wrapper.is_some(),
        })
    }

    pub(crate) fn fragment(
        &mut self,
        fragment: &'p Fragment,
    ) -> Result<FragmentLayout<'p>, Refusal> {
        let mut children = Vec::new();
        for child in &fragment.children {
            match child {
                FragmentChild::Expression {
                    hole: Some(hole), ..
                } => {
                    if matches!(hole, Hole::Condition(_)) {
                        self.request_memo();
                    }
                    self.request_memo();
                }
                FragmentChild::Spread { dynamic: true, .. } => self.request_memo(),
                FragmentChild::Node(node) => children.push(self.node(node)?),
                FragmentChild::Show { hole, .. } => {
                    if let Some(hole) = hole {
                        if matches!(hole, Hole::Condition(_)) {
                            self.request_memo();
                        }
                        self.request_memo();
                    }
                }
                FragmentChild::Text { .. }
                | FragmentChild::Expression { hole: None, .. }
                | FragmentChild::Spread { .. } => {}
            }
        }
        Ok(FragmentLayout {
            plan: fragment,
            children,
        })
    }
}

/// Whether the children prop is a getter: several children, or one that is dynamic, an
/// element, a component or a fragment.
pub(crate) fn children_getter(component: &Component) -> bool {
    match component.children.as_slice() {
        [] => false,
        [ComponentChild::Text { .. }] => false,
        [ComponentChild::Expression { dynamic, .. } | ComponentChild::Spread { dynamic, .. }] => {
            *dynamic
        }
        [ComponentChild::Node(_)] => true,
        [_, _, ..] => true,
    }
}

/// How many objects a component's props are written as (a spread flushes the props before it
/// into their own object; the children are the last prop), and whether a dynamic spread forces
/// `mergeProps` even around one.
fn props_objects(component: &Component) -> (usize, bool) {
    let mut objects = 0;
    let mut running = false;
    let mut forced = false;
    for prop in component.props.iter().filter(|prop| !prop.is_dropped_ref()) {
        match prop {
            PropEntry::Spread { dynamic, .. } => {
                objects += usize::from(running) + 1;
                running = false;
                forced |= *dynamic;
            }
            PropEntry::Bare { .. }
            | PropEntry::Text { .. }
            | PropEntry::Value { .. }
            | PropEntry::Ref { .. } => running = true,
        }
    }
    running |= !component.children.is_empty();
    (objects + usize::from(running), forced)
}
