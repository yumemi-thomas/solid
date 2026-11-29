//! The SSR output mode: each native root becomes a template of string parts that the runtime's
//! `ssr` joins with the root's escaped holes.
//!
//! Emission has two steps, so nothing changes the tree before every root is known to be
//! supported:
//!
//! 1. [`SsrEmitter::layout`] decides each root's output in emit order: its template parts (the
//!    templates registered and deduplicated as they are met), its `_v$` temps and what each holds,
//!    and the helpers it imports, with one shared [`Names`] and [`Imports`]. It answers
//!    [`Refusal::Unsupported`] for anything outside the implemented subset, and
//!    [`Refusal::Error`] for the compile errors legacy reports while lowering a root (a removed
//!    attribute, a fragment child, markup a browser would parse differently).
//! 2. [`build`] turns a layout into nodes for the `jsx` pass to splice, moving the hole
//!    expressions out of the root's JSX. Where a root's temps are declared (before its statement,
//!    or bare in the scope Babel's `Scope.push` picks) is the splicer's: it depends on the code
//!    around the root, which the splicer walks.
//!
//! Implemented: native roots without holes at every site (static attributes, text, folded
//! expressions, nested elements; `prop:` and event handlers dropped), templates deduplicated
//! after the ASCII conversion, `validate` as each root is lowered, the removed-attribute and
//! fragment-child errors.

#![deny(clippy::wildcard_enum_match_arm)]

use oxc_span::Span;
use rustc_hash::FxHashMap;
use solid_kernel::{Diagnostic, Imports, Names};
use solid_plan::{Lower, PlanNode, Plans, RootKey, Unsupported};

mod attrs;
pub mod build;
mod lower;
mod template;

pub use build::{Built, build_node, build_prelude};

pub struct SsrOptions<'o> {
    pub module_name: &'o str,
    pub hydratable: bool,
    pub validate: bool,
    /// Memoize the tests of conditional holes.
    pub wrap_conditionals: bool,
    /// The memo helper (`memo` by default); `None` when `memoWrapper` is off.
    pub memo_wrapper: Option<&'o str>,
    /// `sourceNames.components`: keep `createComponent` and name each call.
    pub component_names: bool,
    /// `sourceNames.locations`: the root-relative path each component's `loc` starts with.
    pub location_base: Option<&'o str>,
    /// `hoistProps`: share the shape of component props objects.
    pub hoist_props: bool,
}

/// Why the SSR emitter does not produce output for a module.
#[derive(Debug)]
pub enum Refusal {
    Unsupported(Unsupported),
    /// The compile error legacy reports.
    Error(Diagnostic),
}

impl From<Unsupported> for Refusal {
    fn from(unsupported: Unsupported) -> Self {
        Refusal::Unsupported(unsupported)
    }
}

/// The helpers in the order their imports print, fixed by the transform rather than by use
/// (the built-ins follow, in first-use order).
const HELPERS: &[&str] = &[
    "memo",
    "scope",
    "escape",
    "ssr",
    "ssrHydrationKey",
    "ssrSelect",
    "ssrIn",
    "ssrOption",
    "ssrAttribute",
    "ssrClassName",
    "ssrStyle",
    "ssrStyleProperty",
    "ssrStyleProperties",
    "ssrGroup",
    "ssrElement",
    "ssrElementAttribute",
    "mergeProps",
    "createComponent",
    "applyRef",
    "ssrLinkClaim",
];

fn helper_rank(name: &str) -> u32 {
    HELPERS
        .iter()
        .position(|helper| *helper == name)
        .expect("a known helper") as u32
}

/// A registered template: its parts, joined by the root's values at runtime.
#[derive(Debug)]
pub struct Template {
    pub name: String,
    pub parts: Vec<String>,
}

/// What one root emits.
#[derive(Debug)]
pub enum NodeLayout {
    Template(RootLayout),
}

/// A native root: `_$ssr(_tmpl$N, ...values)`.
#[derive(Debug)]
pub struct RootLayout {
    /// The root element's span, which its call carries.
    pub span: Span,
    pub template: String,
    /// How many parts the template has: values are passed only to one of several.
    pub parts: usize,
}

/// Registers a template's parts after the ASCII conversion, deduplicated on them (the first
/// registration keeps its name); returns its name and part count.
pub(crate) fn register(
    templates: &mut Vec<Template>,
    names: &mut Names<'_>,
    parts: Vec<String>,
) -> (String, usize) {
    let parts = template::ascii_parts(parts);
    let count = parts.len();
    if let Some(existing) = templates.iter().find(|t| t.parts == parts) {
        return (existing.name.clone(), count);
    }
    let name = names.fresh("_tmpl$");
    templates.push(Template {
        name: name.clone(),
        parts,
    });
    (name, count)
}

#[derive(Debug, Default)]
pub struct Layout {
    pub roots: FxHashMap<RootKey, NodeLayout>,
    pub templates: Vec<Template>,
}

pub struct SsrEmitter<'o> {
    pub options: &'o SsrOptions<'o>,
}

impl<'o> SsrEmitter<'o> {
    pub fn new(options: &'o SsrOptions<'o>) -> Self {
        Self { options }
    }

    /// Lays out every root of `program` in the order legacy lowers them
    /// ([`solid_plan::traverse`]); a root's compile error is the first in that order.
    pub fn layout(
        &self,
        program: &oxc_ast::ast::Program<'_>,
        plans: &Plans,
        names: &mut Names<'_>,
        imports: &mut Imports,
        source: &str,
    ) -> Result<Layout, Refusal> {
        // Not yet: a root inside another's expressions (its escape position and where its
        // temps go depend on the parent's output), and the `this` capture.
        if let Some(root) = plans.roots.values().find(|root| root.parent.is_some()) {
            return Err(Unsupported::new(root.span, "SSR nested root").into());
        }
        if let Some(key) = plans.this_capturers.iter().next() {
            return Err(Unsupported::new(plans.root(*key).span, "SSR this capture").into());
        }
        let mut lowering = RootLowering {
            emitter: self,
            plans,
            names,
            imports,
            source,
            layout: Layout::default(),
        };
        solid_plan::traverse(program, plans, &mut lowering, solid_plan::Mode::Ssr)?;
        Ok(lowering.layout)
    }
}

/// Lays out each root when the traversal reaches it, and describes its output.
struct RootLowering<'e, 'o, 'n, 't, 'p> {
    emitter: &'e SsrEmitter<'o>,
    plans: &'p Plans,
    names: &'n mut Names<'t>,
    imports: &'n mut Imports,
    source: &'e str,
    layout: Layout,
}

impl Lower for RootLowering<'_, '_, '_, '_, '_> {
    type Error = Refusal;

    fn capture_name(&mut self) -> String {
        self.names.fresh("_self$")
    }

    fn lower(&mut self, key: RootKey, _shape: bool) -> Result<solid_plan::Shape, Refusal> {
        let root = self.plans.root(key);
        let layout = match &root.node {
            PlanNode::Element(element) => lower::Lowering {
                emitter: self.emitter,
                names: self.names,
                imports: self.imports,
                templates: &mut self.layout.templates,
                source: self.source,
            }
            .root(element)
            .map(NodeLayout::Template)?,
            PlanNode::Component(_) => {
                return Err(Unsupported::new(root.span, "SSR component").into());
            }
            PlanNode::Fragment(_) => {
                return Err(Unsupported::new(root.span, "SSR fragment").into());
            }
            PlanNode::Text(_) | PlanNode::Insert(_) | PlanNode::Foreign(_) => {
                unreachable!("not a root")
            }
        };
        self.layout.roots.insert(key, layout);
        Ok(solid_plan::Shape {
            setup: Vec::new(),
            value: solid_plan::Out::none(),
        })
    }
}
