//! Built-in shadowing: whether a JSX tag spelled like a configured built-in (`<For>`, `<Show>`)
//! names a binding of the module, in which case the transform leaves it alone instead of
//! importing the built-in.
//!
//! The legacy transform asks Babel's `scope.hasBinding`, which registers every declaration of a
//! scope up front, so a declaration later in the same scope still counts. Oxc's scoping answers
//! the same question: the tag's reference resolves. Two cases answer [`Shadowing::Unknown`]
//! because the legacy scan disagrees with scoping there: a tag that resolves only to an enum or
//! a namespace (legacy does not register those), and a tag that does not resolve while a
//! binding of that name exists in an enclosing scope (a type-only import, which legacy does
//! register). A lexical declaration in a `switch` case also differs (legacy does not register
//! it); no input has one, and it reads as shadowed here.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::{Scoping, SymbolFlags};
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shadowing {
    Shadowed,
    Unshadowed,
    Unknown,
}

/// The answer for every JSX tag identifier spelled like a built-in, keyed by the tag's
/// `IdentifierReference` node.
#[derive(Debug, Default)]
pub struct BuiltinShadowing(FxHashMap<NodeId, Shadowing>);

impl BuiltinShadowing {
    pub fn get(&self, tag: NodeId) -> Option<Shadowing> {
        self.0.get(&tag).copied()
    }
}

pub(crate) fn analyze(
    program: &Program<'_>,
    scoping: &Scoping,
    built_ins: &[&str],
) -> BuiltinShadowing {
    let mut scan = Scan {
        scoping,
        built_ins,
        found: FxHashMap::default(),
    };
    if !built_ins.is_empty() {
        scan.visit_program(program);
    }
    BuiltinShadowing(scan.found)
}

struct Scan<'s> {
    scoping: &'s Scoping,
    built_ins: &'s [&'s str],
    found: FxHashMap<NodeId, Shadowing>,
}

impl<'a> Visit<'a> for Scan<'_> {
    fn visit_jsx_element_name(&mut self, name: &JSXElementName<'a>) {
        if let JSXElementName::IdentifierReference(identifier) = name
            && self.built_ins.contains(&identifier.name.as_str())
        {
            self.found
                .insert(identifier.node_id(), self.answer(identifier));
        }
        walk::walk_jsx_element_name(self, name);
    }
}

impl Scan<'_> {
    fn answer(&self, identifier: &IdentifierReference<'_>) -> Shadowing {
        let Some(reference) = identifier.reference_id.get() else {
            return Shadowing::Unknown;
        };
        let reference = self.scoping.get_reference(reference);
        if let Some(symbol) = reference.symbol_id() {
            let flags = self.scoping.symbol_flags(symbol);
            let legacy_registers = flags.intersects(
                SymbolFlags::Variable
                    | SymbolFlags::CatchVariable
                    | SymbolFlags::Function
                    | SymbolFlags::Class
                    | SymbolFlags::Import
                    | SymbolFlags::TypeImport,
            );
            return if legacy_registers {
                Shadowing::Shadowed
            } else {
                Shadowing::Unknown
            };
        }
        let declared = self
            .scoping
            .scope_ancestors(reference.scope_id())
            .any(|scope| self.scoping.get_binding(scope, identifier.name).is_some());
        if declared {
            Shadowing::Unknown
        } else {
            Shadowing::Unshadowed
        }
    }
}
