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
//! Implemented: modules without JSX roots.

#![deny(clippy::wildcard_enum_match_arm)]

use rustc_hash::FxHashMap;
use solid_kernel::{Diagnostic, Imports, Names};
use solid_plan::{Lower, Plans, RootKey, Unsupported};

pub mod build;

pub use build::build_prelude;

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

#[allow(dead_code)]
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
pub enum NodeLayout {}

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
    /// ([`solid_plan::traverse`]).
    pub fn layout(
        &self,
        program: &oxc_ast::ast::Program<'_>,
        plans: &Plans,
        names: &mut Names<'_>,
        imports: &mut Imports,
        source: &str,
    ) -> Result<Layout, Refusal> {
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
#[allow(dead_code)]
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
        Err(Unsupported::new(root.span, "SSR root").into())
    }
}
