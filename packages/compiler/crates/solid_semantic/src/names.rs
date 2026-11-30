//! The names a generated binding must not take, and the names user code assigns to.
//!
//! Both are whole-program and position-blind, like Babel's `generateUid` collision set and the
//! legacy `scan_taken_names` they reproduce: every binding and every identifier reference counts
//! as taken (at any depth, types included), and every identifier that is the target of an
//! assignment or update counts as reassigned. Labels, JSX tag names written in lower case,
//! member and property names do not count.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use rustc_hash::FxHashSet;

/// Every name a binding or reference in the module spells that starts with `_`, as every name
/// the JSX transform generates does (`_el$`, `_tmpl$2`, …): the others can never collide.
#[derive(Debug, Default)]
pub struct TakenNames(FxHashSet<String>);

impl TakenNames {
    /// Whether the module spells `name`, a generated name (it starts with `_`).
    pub fn contains(&self, name: &str) -> bool {
        debug_assert!(name.starts_with('_'), "not a generated name: {name}");
        self.0.contains(name)
    }
}

/// The taken names and the reassigned names, in one walk. Legacy scans after `<Show>` is
/// lowered: a lowered callback's parameter and its reads are gone by then.
pub(crate) fn scan(
    program: &Program<'_>,
    show: Option<&crate::ShowFacts>,
) -> (TakenNames, FxHashSet<String>) {
    let mut scan = Scan::default();
    if let Some(show) = show {
        scan.lowered_callbacks = show.callback_containers().collect();
        scan.lowered_reads = show
            .substitutions()
            .map(|(call, _)| call)
            .chain(show.bare_reads())
            .collect();
    }
    scan.visit_program(program);
    (TakenNames(scan.taken), scan.reassigned)
}

#[derive(Default)]
struct Scan {
    taken: FxHashSet<String>,
    reassigned: FxHashSet<String>,
    /// The lowered `<Show>` callbacks, whose parameters the lowering removes.
    lowered_callbacks: FxHashSet<oxc_syntax::node::NodeId>,
    /// Their `u()` calls, which become copies of `when`, and bare reads, which become arrows
    /// returning one.
    lowered_reads: FxHashSet<oxc_syntax::node::NodeId>,
}

impl Scan {
    fn take(&mut self, name: &str) {
        if name.starts_with('_') && !self.taken.contains(name) {
            self.taken.insert(name.to_owned());
        }
    }
}

impl<'a> Visit<'a> for Scan {
    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        if self.lowered_callbacks.contains(&it.node_id()) {
            return self.visit_arrow_function_body(&it.body);
        }
        walk::walk_arrow_function_expression(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if !self.lowered_reads.contains(&it.node_id()) {
            walk::walk_call_expression(self, it);
        }
    }

    fn visit_binding_identifier(&mut self, it: &BindingIdentifier<'a>) {
        self.take(&it.name);
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if self.lowered_reads.is_empty() || !self.lowered_reads.contains(&it.node_id()) {
            self.take(&it.name);
        }
    }

    // Only a target that is itself an identifier counts: `a = 1`, `[a] = x`, `for (a of x)`.
    // A shorthand property in a destructuring assignment (`({ a } = x)`) reaches the visitor as
    // a reference, not a target, and does not.
    fn visit_assignment_target(&mut self, it: &AssignmentTarget<'a>) {
        if let AssignmentTarget::AssignmentTargetIdentifier(identifier) = it {
            self.reassigned.insert(identifier.name.to_string());
        }
        walk::walk_assignment_target(self, it);
    }

    fn visit_update_expression(&mut self, it: &UpdateExpression<'a>) {
        if let SimpleAssignmentTarget::AssignmentTargetIdentifier(identifier) = &it.argument {
            self.reassigned.insert(identifier.name.to_string());
        }
        walk::walk_update_expression(self, it);
    }
}
