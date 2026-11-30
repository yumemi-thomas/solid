//! Lays out component calls and fragments: the helpers and built-ins they import, the `_ref$`
//! names of their refs, and the layouts of the elements, components and fragments they lower in
//! place, in the order legacy allocates them (callee, props in source order, then children).

use solid_plan::{
    Callee, Component, ComponentChild, ComponentRef, Fragment, FragmentChild, Hole, PropEntry,
    PropForm,
};

use crate::lower::Lowering;
use crate::{ComponentLayout, FragmentLayout, Label, Refusal};

impl<'p> Lowering<'_, '_, '_, '_, '_, 'p> {
    pub(crate) fn component(
        &mut self,
        component: &'p Component,
    ) -> Result<ComponentLayout<'p>, Refusal> {
        self.request("createComponent");
        if let Callee::BuiltIn(name) = &component.callee {
            // Built-ins print after every helper, in the order they are first used.
            let (rank, module) = self.emitter.built_in_import(self.universal);
            self.cx
                .imports
                .request(rank, module, name, &format!("_${name}"));
        }
        let mut ref_ids = Vec::new();
        for prop in &component.props {
            // Legacy's universal protocol names a ref it drops (one with no assignable target,
            // or written without an expression) before it drops it; the DOM's names none.
            // A ref Babel drops is never written, nor the roots in it.
            if let PropEntry::Ref {
                value,
                kind: ComponentRef::Dropped,
                ..
            } = prop
            {
                self.drop_source(value.0);
            }
            if self.universal && (prop.is_dropped_ref() || prop.is_literal_ref()) {
                self.request("applyRef");
                self.cx.names.fresh("_ref$");
                continue;
            }
            match prop {
                PropEntry::Value {
                    form: PropForm::Condition(_),
                    ..
                } => self.request_memo(),
                PropEntry::Ref {
                    kind: ComponentRef::Call | ComponentRef::Assignable,
                    ..
                } => {
                    self.request("applyRef");
                    ref_ids.push(self.cx.names.fresh("_ref$"));
                }
                // `_ref$`, then the target's temps.
                PropEntry::Ref {
                    kind: ComponentRef::AssignableOnce { computed },
                    ..
                } => {
                    self.request("applyRef");
                    ref_ids.push(self.cx.names.fresh("_ref$"));
                    ref_ids.extend(solid_props::target_temp_ids(*computed, |base| {
                        self.cx.names.fresh(base)
                    }));
                }
                PropEntry::Bare { .. }
                | PropEntry::Text { .. }
                | PropEntry::Value { .. }
                | PropEntry::Spread { .. }
                | PropEntry::Ref { .. } => {}
            }
        }
        let several = component.children.len() > 1;
        let mut children = Vec::new();
        for child in &component.children {
            match child {
                ComponentChild::Expression {
                    dynamic, condition, ..
                } => {
                    if condition.is_some() {
                        self.request_memo();
                    }
                    // Several children read a dynamic one through `memo`.
                    if several && *dynamic {
                        self.request_memo();
                    }
                }
                ComponentChild::Spread { dynamic, .. } => {
                    if several && *dynamic {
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
        let options = self.emitter.options;
        let label = options.component_names.then(|| Label {
            name: component.label.clone(),
            loc: options
                .location_base
                .map(|base| self.loc(base, component.opening_span.start)),
        });
        Ok(ComponentLayout {
            plan: component,
            ref_ids,
            children,
            label,
            merge,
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
                FragmentChild::Show {
                    hole: Some(hole), ..
                } => {
                    if matches!(hole, Hole::Condition(_)) {
                        self.request_memo();
                    }
                    self.request_memo();
                }
                FragmentChild::Spread { dynamic: true, .. } => self.request_memo(),
                FragmentChild::Node(node) => children.push(self.node(node)?),
                FragmentChild::Text { .. }
                | FragmentChild::Expression { hole: None, .. }
                | FragmentChild::Show { hole: None, .. }
                | FragmentChild::Spread { .. } => {}
            }
        }
        Ok(FragmentLayout {
            plan: fragment,
            children,
        })
    }
}

/// How many objects a component's props are written as (a spread flushes the props before it
/// into their own object; the children are the last prop), and whether a dynamic spread forces
/// `mergeProps` even around one.
pub(crate) fn props_objects(component: &Component) -> (usize, bool) {
    let mut objects = 0;
    let mut running = false;
    let mut forced = false;
    // The ref protocol drops a `ref` written without an expression.
    for prop in component
        .props
        .iter()
        .filter(|prop| !prop.is_literal_ref() && !prop.is_dropped_ref())
    {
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
