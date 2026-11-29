//! The order roots are emitted in.
//!
//! Every generated name, the helper import order and the delegated-event order follow the order
//! legacy lowers roots in: top-down, outer root first, its nested roots after, in each mode's
//! output order. Emitting in that order with one shared `Names` and `Imports` reproduces the
//! numbering; the results are spliced into the tree afterwards, inner roots into their
//! placeholders.

use crate::{Plans, Root, RootKey};

/// When a nested root is lowered relative to the statement holding its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// While the statement is processed (raw JSX the parent's replacement keeps).
    Statement,
    /// After every statement of the enclosing list (JSX in setup statements inserted before
    /// the parent's statement).
    ContainerEnd,
}

/// The nested roots of a root in the order a mode's output holds them.
pub trait NestedOrder {
    fn nested_order(&self, root: &Root, plans: &Plans) -> Vec<(RootKey, Phase)>;
}

/// Roots in emission order: each top-level root in source order, followed by its nested roots
/// as the emitter orders them, depth first.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EmitOrder(pub Vec<RootKey>);

pub fn emit_order(plans: &Plans, emitter: &impl NestedOrder) -> EmitOrder {
    let mut order = Vec::with_capacity(plans.roots.len());
    for &key in &plans.top_level {
        push_subtree(plans, emitter, key, &mut order);
    }
    EmitOrder(order)
}

fn push_subtree(plans: &Plans, emitter: &impl NestedOrder, key: RootKey, order: &mut Vec<RootKey>) {
    order.push(key);
    let root = plans.root(key);
    let nested = emitter.nested_order(root, plans);
    // Container-end roots wait for the statement-phase ones of the same parent.
    for phase in [crate::Phase::Statement, crate::Phase::ContainerEnd] {
        for &(child, child_phase) in &nested {
            if child_phase == phase {
                push_subtree(plans, emitter, child, order);
            }
        }
    }
}
