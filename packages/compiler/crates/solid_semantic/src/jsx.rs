//! JSX classification: whether an expression can change after it is first read.
//!
//! An expression is dynamic when it contains a call, an `import()`, a tagged template, a member
//! access, a spread or an `in` test, outside any nested function. With tags checked, nested JSX
//! counts as dynamic too; without, nested JSX is skipped entirely. A member of an
//! `import * as ns` namespace is static at the top of the expression. A `/*@static*/` comment
//! before the expression marks it static.
//!
//! Every expression inside a JSX root gets both answers, computed bottom-up in one pass over
//! the tree, so a question costs a lookup instead of a walk. The same pass records where each
//! subtree that holds JSX ends ([`Extents`]), which the traversal and the splicers use to find
//! the roots inside a node without reading spans (a generated node has none to read).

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
    /// By node id (semantic analysis numbers nodes densely from 0); `None` outside JSX.
    nodes: Vec<Option<Dynamic>>,
    /// How many nodes have an answer.
    answered: usize,
    extents: Extents,
}

/// The nodes whose subtrees hold JSX, each with the last node of its subtree that holds JSX;
/// JSX's own nodes (elements, fragments, their attributes and containers) are left out, the plan
/// knows which roots each root holds. Semantic analysis numbers nodes in pre-order, so a subtree
/// is a range of ids from its node, and its JSX lies in the range up to that last node.
#[derive(Debug, Default)]
pub struct Extents(Vec<(NodeId, NodeId)>);

impl Extents {
    /// The last node holding JSX in `node`'s subtree, when it holds JSX and is not part of a
    /// JSX node.
    pub fn of(&self, node: NodeId) -> Option<NodeId> {
        let index = self.0.binary_search_by_key(&node, |&(node, _)| node).ok()?;
        Some(self.0[index].1)
    }

    /// Whether `node`'s subtree holds `inner`, `node` itself included.
    pub fn holds(&self, node: NodeId, inner: NodeId) -> bool {
        node == inner || (node < inner && self.of(node).is_some_and(|last| inner <= last))
    }
}

impl JsxFacts {
    pub fn get(&self, node: NodeId) -> Option<Dynamic> {
        self.nodes.get(node.index()).copied().flatten()
    }

    fn insert(&mut self, node: NodeId, dynamic: Dynamic) {
        let index = node.index();
        if index >= self.nodes.len() {
            self.nodes.resize(index + 1, None);
        }
        if self.nodes[index].replace(dynamic).is_none() {
            self.answered += 1;
        }
    }

    pub fn extents(&self) -> &Extents {
        &self.extents
    }

    pub fn len(&self) -> usize {
        self.answered
    }

    pub fn is_empty(&self) -> bool {
        self.answered == 0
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
        shows: shows.filter(|shows| !shows.is_empty()),
        module,
        scoping,
        // Most modules spell no marker: the per-node comment search is skipped then.
        marker: Some(options.static_marker).filter(|&marker| module.has_marker(marker)),
        namespaces: namespace_imports(&module.program),
        stack: Vec::new(),
        jsx_depth: 0,
        facts: JsxFacts::default(),
        unadjusted: FxHashMap::default(),
    };
    collector.visit_program(&module.program);
    // Recorded as each subtree was left: sorted by node for lookups.
    collector.facts.extents.0.sort_unstable();
    collector.facts
}

/// A node of JSX's own structure: an element or fragment and the parts that can hold JSX.
fn is_jsx_structure(kind: AstKind<'_>) -> bool {
    matches!(
        kind,
        AstKind::JSXElement(_)
            | AstKind::JSXFragment(_)
            | AstKind::JSXOpeningElement(_)
            | AstKind::JSXAttribute(_)
            | AstKind::JSXSpreadAttribute(_)
            | AstKind::JSXExpressionContainer(_)
            | AstKind::JSXSpreadChild(_)
    )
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
    /// The last node of the subtree that holds JSX (not part of the classification).
    last: NodeId,
}

impl Bits {
    const BOTH: Self = Self {
        with_tags: true,
        without_tags: true,
        jsx: false,
        last: NodeId::ROOT,
    };
    const NONE: Self = Self {
        with_tags: false,
        without_tags: false,
        jsx: false,
        last: NodeId::ROOT,
    };

    fn or(self, other: Self) -> Self {
        Self {
            with_tags: self.with_tags || other.with_tags,
            without_tags: self.without_tags || other.without_tags,
            jsx: self.jsx || other.jsx,
            last: self.last.max(other.last),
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
    /// The `<Show>` elements legacy lowers, when there are any.
    shows: Option<&'m crate::ShowFacts>,
    module: &'m Module<'a>,
    scoping: &'m Scoping,
    /// The static marker, when a comment of the module reads it.
    marker: Option<&'m str>,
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
                let when = self.facts.get(*when).unwrap_or_default();
                let bits = Bits {
                    with_tags: when.with_tags,
                    without_tags: when.without_tags,
                    ..Bits::NONE
                };
                (bits, bits)
            }
            None => {
                let (root, contribution) = self.classify(kind, children);
                (root, self.lowered_show(kind).unwrap_or(contribution))
            }
        };
        // Only a subtree that holds JSX has an extent, and only its children that hold JSX
        // extend it: the roots it holds lie in them.
        let node = (contribution.jsx || self.jsx_depth > 0).then(|| kind.node_id());
        let last = match node {
            Some(node) if contribution.jsx => children.last.max(node),
            _ => NodeId::ROOT,
        };
        if let Some(node) = node.filter(|_| self.jsx_depth > 0) {
            let adjusted = self.namespace_member(kind, root);
            if adjusted.with_tags != root.with_tags || adjusted.without_tags != root.without_tags {
                self.unadjusted.insert(node, root);
            }
            let root = adjusted;
            // A copy of `when` lies where no comment precedes it.
            let marked = substituted.is_none()
                && self
                    .marker
                    .is_some_and(|marker| self.module.is_marked(kind.span().start, marker));
            let opens_marked = match (kind, self.marker) {
                (AstKind::JSXSpreadAttribute(spread), Some(marker)) => self
                    .module
                    .opens_with_marker(spread.span.start + 1, spread.argument.span().start, marker),
                _ => false,
            };
            self.facts.insert(
                node,
                Dynamic {
                    with_tags: root.with_tags,
                    without_tags: root.without_tags,
                    marked,
                    has_jsx: root.jsx,
                    opens_marked,
                },
            );
        }
        if let Some(node) = node
            && contribution.jsx
            && !is_jsx_structure(kind)
        {
            self.facts.extents.0.push((node, last));
        }
        if let Some(parent) = self.stack.last_mut() {
            *parent = parent.or(Bits {
                last,
                ..contribution
            });
        }
        if matches!(kind, AstKind::JSXElement(_) | AstKind::JSXFragment(_)) {
            self.jsx_depth -= 1;
        }
    }
}

impl Collector<'_, '_> {
    /// What a `<Show>` legacy lowers in place (`{when ? <>children</> : fallback}`, the child of
    /// an element or fragment) contributes to its parent: what the ternary reads, not an
    /// opaque element. Legacy classifies the parent after the rewrite.
    fn lowered_show(&self, kind: AstKind<'_>) -> Option<Bits> {
        let AstKind::JSXElement(element) = kind else {
            return None;
        };
        let lowering = self.shows?.get(element.node_id())?;
        if lowering.form != crate::ShowForm::Container {
            return None;
        }
        let ternary = crate::show::dynamics(&self.facts, element, lowering)?.ternary;
        Some(Bits {
            with_tags: ternary.with_tags,
            without_tags: ternary.without_tags,
            jsx: true,
            ..Bits::NONE
        })
    }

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
                    ..Bits::NONE
                },
                Bits {
                    with_tags: true,
                    without_tags: false,
                    ..Bits::NONE
                },
            ),
            AstKind::JSXFragment(fragment) => {
                let has_children = !fragment.children.is_empty();
                (
                    Bits {
                        with_tags: has_children || children.with_tags,
                        without_tags: children.without_tags,
                        ..Bits::NONE
                    },
                    Bits {
                        with_tags: has_children,
                        without_tags: false,
                        ..Bits::NONE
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
                        self.facts.get(id).map(|p| Bits {
                            with_tags: p.with_tags,
                            without_tags: p.without_tags,
                            ..Bits::NONE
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
