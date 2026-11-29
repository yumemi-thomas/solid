//! JSX classification: whether an expression can change after it is first read.
//!
//! An expression is dynamic when it contains a call, an `import()`, a tagged template, a member
//! access, a spread or an `in` test, outside any nested function. With tags checked, nested JSX
//! counts as dynamic too; without, nested JSX is skipped entirely. A member of an
//! `import * as ns` namespace is static at the top of the expression. A `/*@static*/` comment
//! before the expression marks it static.
//!
//! Every expression inside a JSX root gets both answers, computed bottom-up in one pass over
//! the tree, so a question costs a lookup instead of a walk.

use oxc_ast::{AstKind, ast::*};
use oxc_ast_visit::Visit;
use oxc_semantic::Scoping;
use oxc_span::GetSpan;
use oxc_syntax::{node::NodeId, symbol::SymbolId};
use rustc_hash::{FxHashMap, FxHashSet};
use solid_syntax::Module;

use crate::Options;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dynamic {
    /// Dynamic when nested JSX counts as dynamic.
    pub with_tags: bool,
    /// Dynamic when nested JSX is skipped.
    pub without_tags: bool,
    /// A static-marker comment precedes the expression.
    pub marked: bool,
    /// The expression is JSX or holds JSX, inside functions too: a root of its own.
    pub has_jsx: bool,
    /// A spread attribute that opens with a static-marker comment (`{/*@static*/ ...value}`).
    pub opens_marked: bool,
}

impl Dynamic {
    /// The answer for `check_tags`, honoring the static marker when `use_marker`.
    pub fn is_dynamic(self, check_tags: bool, use_marker: bool) -> bool {
        let dynamic = if check_tags {
            self.with_tags
        } else {
            self.without_tags
        };
        dynamic && !(use_marker && self.marked)
    }
}

#[derive(Default)]
pub struct JsxFacts {
    nodes: FxHashMap<NodeId, Dynamic>,
}

impl JsxFacts {
    pub fn get(&self, node: NodeId) -> Option<Dynamic> {
        self.nodes.get(&node).copied()
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

pub(crate) fn analyze(
    module: &Module<'_>,
    scoping: &Scoping,
    options: &Options<'_>,
    shows: Option<&crate::ShowFacts>,
) -> JsxFacts {
    let mut collector = Collector {
        substitutions: shows
            .map(|shows| shows.substitutions().collect())
            .unwrap_or_default(),
        module,
        scoping,
        marker: options.static_marker,
        namespaces: namespace_imports(&module.program),
        stack: Vec::new(),
        jsx_depth: 0,
        facts: JsxFacts::default(),
        unadjusted: FxHashMap::default(),
    };
    collector.visit_program(&module.program);
    collector.facts
}

/// The locals of `import * as name` declarations.
fn namespace_imports(program: &Program<'_>) -> FxHashSet<SymbolId> {
    let mut symbols = FxHashSet::default();
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else {
            continue;
        };
        for specifier in import.specifiers.iter().flatten() {
            if let ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace) = specifier {
                symbols.insert(namespace.local.symbol_id());
            }
        }
    }
    symbols
}

/// What a node's subtree contributes to its parent, for both settings of `check_tags`.
#[derive(Clone, Copy, Default)]
struct Bits {
    with_tags: bool,
    without_tags: bool,
    /// JSX in the subtree (not part of the classification).
    jsx: bool,
}

impl Bits {
    const BOTH: Self = Self {
        with_tags: true,
        without_tags: true,
        jsx: false,
    };
    const NONE: Self = Self {
        with_tags: false,
        without_tags: false,
        jsx: false,
    };

    fn or(self, other: Self) -> Self {
        Self {
            with_tags: self.with_tags || other.with_tags,
            without_tags: self.without_tags || other.without_tags,
            jsx: self.jsx || other.jsx,
        }
    }

    /// The classification of `self`, with the JSX of `children`.
    fn keeping(self, children: Bits) -> Self {
        Self {
            jsx: children.jsx,
            ..self
        }
    }
}

struct Collector<'m, 'a> {
    /// Each `u()` of a lowered `<Show>` callback, by the `when` legacy reads it as.
    substitutions: FxHashMap<NodeId, NodeId>,
    module: &'m Module<'a>,
    scoping: &'m Scoping,
    marker: &'m str,
    namespaces: FxHashSet<SymbolId>,
    /// One entry per open node: the OR of what its finished children contribute.
    stack: Vec<Bits>,
    /// How many JSX roots enclose the current node; only nodes inside one are recorded.
    jsx_depth: u32,
    facts: JsxFacts,
    /// Answers before the namespace rule, for the nodes it changed.
    unadjusted: FxHashMap<NodeId, Bits>,
}

impl<'a> Visit<'a> for Collector<'_, 'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        if matches!(kind, AstKind::JSXElement(_) | AstKind::JSXFragment(_)) {
            self.jsx_depth += 1;
        }
        self.stack.push(Bits::NONE);
    }

    fn leave_node(&mut self, kind: AstKind<'a>) {
        let children = self.stack.pop().unwrap_or_default();
        let substituted = if self.substitutions.is_empty() {
            None
        } else {
            self.substitutions.get(&kind.node_id())
        };
        let (root, contribution) = match substituted {
            // A lowered `<Show>` callback's `u()` is a copy of `when`, classified (and
            // contributing) as `when` is; `when` is classified before the children.
            Some(when) => {
                let when = self.facts.nodes.get(when).copied().unwrap_or_default();
                let bits = Bits {
                    with_tags: when.with_tags,
                    without_tags: when.without_tags,
                    jsx: false,
                };
                (bits, bits)
            }
            None => self.classify(kind, children),
        };
        if self.jsx_depth > 0 {
            let adjusted = self.namespace_member(kind, root);
            if adjusted.with_tags != root.with_tags || adjusted.without_tags != root.without_tags {
                self.unadjusted.insert(kind.node_id(), root);
            }
            let root = adjusted;
            // A copy of `when` lies where no comment precedes it.
            let marked =
                substituted.is_none() && self.module.is_marked(kind.span().start, self.marker);
            let opens_marked = match kind {
                AstKind::JSXSpreadAttribute(spread) => self.module.opens_with_marker(
                    spread.span.start + 1,
                    spread.argument.span().start,
                    self.marker,
                ),
                _ => false,
            };
            self.facts.nodes.insert(
                kind.node_id(),
                Dynamic {
                    with_tags: root.with_tags,
                    without_tags: root.without_tags,
                    marked,
                    has_jsx: root.jsx,
                    opens_marked,
                },
            );
        }
        if let Some(parent) = self.stack.last_mut() {
            *parent = parent.or(contribution);
        }
        if matches!(kind, AstKind::JSXElement(_) | AstKind::JSXFragment(_)) {
            self.jsx_depth -= 1;
        }
    }
}

impl Collector<'_, '_> {
    /// The node's answer when asked about directly, and what it contributes to its parent.
    fn classify(&self, kind: AstKind<'_>, children: Bits) -> (Bits, Bits) {
        let (root, contribution) = self.classify_dynamic(kind, children);
        let jsx = matches!(kind, AstKind::JSXElement(_) | AstKind::JSXFragment(_));
        let with_jsx = |bits: Bits| Bits {
            jsx: jsx || children.jsx,
            ..bits
        };
        (with_jsx(root), with_jsx(contribution))
    }

    fn classify_dynamic(&self, kind: AstKind<'_>, children: Bits) -> (Bits, Bits) {
        match kind {
            AstKind::CallExpression(_)
            | AstKind::ImportExpression(_)
            | AstKind::TaggedTemplateExpression(_)
            | AstKind::StaticMemberExpression(_)
            | AstKind::ComputedMemberExpression(_)
            | AstKind::PrivateFieldExpression(_)
            | AstKind::SpreadElement(_) => (Bits::BOTH, Bits::BOTH),
            AstKind::BinaryExpression(binary) if binary.operator == BinaryOperator::In => {
                (Bits::BOTH, Bits::BOTH)
            }
            // Function bodies run later; nothing inside makes the function itself dynamic.
            AstKind::Function(_) | AstKind::ArrowFunctionExpression(_) => (Bits::NONE, Bits::NONE),
            // Asked about directly, a JSX root is dynamic with tags checked; without, its own
            // attributes and children decide. Nested, it is opaque.
            AstKind::JSXElement(_) => (
                Bits {
                    with_tags: true,
                    without_tags: children.without_tags,
                    jsx: false,
                },
                Bits {
                    with_tags: true,
                    without_tags: false,
                    jsx: false,
                },
            ),
            AstKind::JSXFragment(fragment) => {
                let has_children = !fragment.children.is_empty();
                (
                    Bits {
                        with_tags: has_children || children.with_tags,
                        without_tags: children.without_tags,
                        jsx: false,
                    },
                    Bits {
                        with_tags: has_children,
                        without_tags: false,
                        jsx: false,
                    },
                )
            }
            _ => (children, children),
        }
    }

    /// `ns.member` and `ns[static]` of a namespace import are static at the top of the question.
    fn namespace_member(&self, kind: AstKind<'_>, root: Bits) -> Bits {
        match kind {
            AstKind::StaticMemberExpression(member) if self.is_namespace(&member.object) => {
                Bits::NONE.keeping(root)
            }
            // Static when the property is: decided without the namespace rule on the property.
            AstKind::ComputedMemberExpression(member) if self.is_namespace(&member.object) => {
                let id = member.expression.node_id();
                self.unadjusted
                    .get(&id)
                    .copied()
                    .or_else(|| {
                        self.facts.nodes.get(&id).map(|p| Bits {
                            with_tags: p.with_tags,
                            without_tags: p.without_tags,
                            jsx: false,
                        })
                    })
                    .unwrap_or(root)
                    .keeping(root)
            }
            _ => root,
        }
    }

    fn is_namespace(&self, object: &Expression<'_>) -> bool {
        let Expression::Identifier(identifier) = object else {
            return false;
        };
        self.scoping
            .get_reference(identifier.reference_id())
            .symbol_id()
            .is_some_and(|symbol| self.namespaces.contains(&symbol))
    }
}
