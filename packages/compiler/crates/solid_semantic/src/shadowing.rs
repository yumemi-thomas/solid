//! Built-in shadowing: whether a JSX tag spelled like a configured built-in (`<For>`, `<Show>`)
//! names a binding of the module, in which case the transform leaves it alone instead of
//! importing the built-in.
//!
//! Scoping answers: the tag shadows the built-in when its reference resolves to a value (a
//! variable, function, class, value import, enum or instantiated namespace), and not when it
//! resolves to nothing or to a type alone (`import type { Show }`, an interface). Legacy asked
//! Babel's `scope.hasBinding`, which registers type-only imports and not enums or namespaces:
//! `<Show>` after `import type { Show }` was written bare, and the import erased.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::{Scoping, SymbolFlags};
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shadowing {
    Shadowed,
    Unshadowed,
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
        let value = identifier
            .reference_id
            .get()
            .and_then(|reference| self.scoping.get_reference(reference).symbol_id())
            .is_some_and(|symbol| {
                self.scoping.symbol_flags(symbol).intersects(
                    SymbolFlags::Value | SymbolFlags::CatchVariable | SymbolFlags::Import,
                )
            });
        if value {
            Shadowing::Shadowed
        } else {
            Shadowing::Unshadowed
        }
    }
}
