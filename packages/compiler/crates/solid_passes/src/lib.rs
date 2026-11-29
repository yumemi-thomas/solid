//! Whole-file passes.
//!
//! A pass declares the facts it reads, then changes the tree. It never analyzes: facts were
//! computed on the untouched tree before the first pass ran, and refer to nodes by `NodeId`.

use oxc_allocator::Allocator;
use oxc_ast::builder::AstBuilder;
use oxc_semantic::{Scoping, SymbolFlags};
use rustc_hash::FxHashSet;
use solid_kernel::Diagnostics;
use solid_plan::{Plans, Unsupported};
use solid_semantic::{Facts, Needs};
use solid_syntax::Module;

pub(crate) mod dce;
pub mod jsx;
pub mod lazy;
pub mod refresh;

pub use jsx::Jsx;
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
    /// Set by a pass that met a construct it does not implement yet; it left the tree as it was.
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

/// Names for generated bindings, spelled like Babel's `generateUid`: `_name`, then `_name2`,
/// `_name3`... A name is free when no binding, unresolved reference or label in the module
/// spells it (enum members do not count), and it was not handed out before.
pub struct Names<'f> {
    scoping: &'f Scoping,
    generated: FxHashSet<String>,
}

impl<'f> Names<'f> {
    pub fn new(scoping: &'f Scoping) -> Self {
        Self {
            scoping,
            generated: FxHashSet::default(),
        }
    }

    pub fn fresh(&mut self, base: &str) -> String {
        let mut candidate = format!("_{base}");
        let mut counter = 1u32;
        while self.is_taken(&candidate) {
            counter += 1;
            candidate = format!("_{base}{counter}");
        }
        self.generated.insert(candidate.clone());
        candidate
    }

    /// Scans the module's names instead of indexing them: a pass asks for a handful.
    fn is_taken(&self, name: &str) -> bool {
        let scoping = self.scoping;
        self.generated.contains(name)
            // Enum members are symbols, but no binding spells them.
            || scoping.symbol_ids().any(|symbol| {
                scoping.symbol_name(symbol) == name
                    && !scoping.symbol_flags(symbol).contains(SymbolFlags::EnumMember)
            })
            || scoping.root_unresolved_references().contains_key(name)
            || scoping.label_ids().any(|label| scoping.label_name(label) == name)
    }
}
