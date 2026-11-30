//! Whole-file passes.
//!
//! A pass declares the facts it reads, then changes the tree. It never analyzes: facts were
//! computed on the untouched tree before the first pass ran, and refer to nodes by `NodeId`.

use oxc_allocator::Allocator;
use oxc_ast::builder::AstBuilder;
use oxc_semantic::{Scoping, SymbolFlags};
use solid_kernel::Diagnostics;
use solid_plan::{Plans, Unsupported};
use solid_semantic::{Facts, Needs};
use solid_syntax::Module;

pub(crate) mod dce;
pub mod jsx;
pub mod lazy;
pub mod refresh;

pub use jsx::{Generate, Jsx};
pub use lazy::Lazy;
pub mod server_fns;
pub mod source_names;

pub use refresh::{Bundler, Refresh};
pub use server_fns::{RuntimeImport, ServerFns, ServerFunction, ServerFunctions};
pub use source_names::SourceNames;

pub trait Pass {
    fn name(&self) -> &'static str;
    fn needs(&self) -> Needs;
    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>);
}

pub struct PassCx<'a, 'f> {
    pub ast: AstBuilder<'a>,
    pub facts: &'f Facts,
    /// The render plans, when a pass declared `Needs::PLANS`.
    pub plans: Option<&'f Plans>,
    pub diagnostics: &'f mut Diagnostics,
    /// What the server-function pass extracted, for the host's manifest.
    pub server_functions: ServerFunctions,
    /// Set by a pass whose invariant broke (the internal compile error); it left the tree as it
    /// was.
    pub unsupported: Option<Unsupported>,
    changed: bool,
}

impl<'a, 'f> PassCx<'a, 'f> {
    pub fn new(
        allocator: &'a Allocator,
        facts: &'f Facts,
        diagnostics: &'f mut Diagnostics,
    ) -> Self {
        Self {
            ast: AstBuilder::new(allocator),
            facts,
            plans: None,
            diagnostics,
            server_functions: ServerFunctions::default(),
            unsupported: None,
            changed: false,
        }
    }

    pub fn with_plans(mut self, plans: &'f Plans) -> Self {
        self.plans = Some(plans);
        self
    }

    /// Records that the tree changed, so the pipeline prints it.
    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    pub fn changed(&self) -> bool {
        self.changed
    }
}

/// Whether a module spells `name`: a binding, an unresolved reference or a label (enum members
/// are symbols, but no binding spells them). For `solid_kernel::Names` in passes that, like
/// Babel's `generateUid`, avoid every name of the module. Scans instead of indexing: such a
/// pass asks for a handful of names.
pub fn spelled_in(scoping: &Scoping) -> impl Fn(&str) -> bool + '_ {
    move |name| {
        scoping.symbol_ids().any(|symbol| {
            scoping.symbol_name(symbol) == name
                && !scoping
                    .symbol_flags(symbol)
                    .contains(SymbolFlags::EnumMember)
        }) || scoping.root_unresolved_references().contains_key(name)
            || scoping
                .label_ids()
                .any(|label| scoping.label_name(label) == name)
    }
}
