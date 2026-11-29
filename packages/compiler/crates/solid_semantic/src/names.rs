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

/// Every name a binding or reference in the module spells.
#[derive(Debug, Default)]
pub struct TakenNames(FxHashSet<String>);

impl TakenNames {
    pub fn contains(&self, name: &str) -> bool {
        self.0.contains(name)
    }
}

/// The taken names and the reassigned names, in one walk.
pub(crate) fn scan(program: &Program<'_>) -> (TakenNames, FxHashSet<String>) {
    let mut scan = Scan::default();
    scan.visit_program(program);
    (TakenNames(scan.taken), scan.reassigned)
}

#[derive(Default)]
struct Scan {
    taken: FxHashSet<String>,
    reassigned: FxHashSet<String>,
}

impl Scan {
    fn take(&mut self, name: &str) {
        if !self.taken.contains(name) {
            self.taken.insert(name.to_owned());
        }
    }
}

impl<'a> Visit<'a> for Scan {
    fn visit_binding_identifier(&mut self, it: &BindingIdentifier<'a>) {
        self.take(&it.name);
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        self.take(&it.name);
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
