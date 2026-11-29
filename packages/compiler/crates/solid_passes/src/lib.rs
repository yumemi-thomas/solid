//! Whole-file passes.
//!
//! A pass declares the facts it reads, then changes the tree. It never analyzes: facts were
//! computed on the untouched tree before the first pass ran, and refer to nodes by `NodeId`.

use oxc_allocator::Allocator;
use oxc_ast::builder::AstBuilder;
use solid_kernel::Diagnostics;
use solid_semantic::{Facts, Needs};
use solid_syntax::Module;

pub mod lazy;

pub use lazy::Lazy;

pub trait Pass {
    fn name(&self) -> &'static str;
    fn needs(&self) -> Needs;
    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>);
}

pub struct PassCx<'a, 'f> {
    pub ast: AstBuilder<'a>,
    pub facts: &'f Facts,
    pub diagnostics: &'f mut Diagnostics,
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
            diagnostics,
            changed: false,
        }
    }

    /// Records that the tree changed, so the pipeline prints it.
    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    pub fn changed(&self) -> bool {
        self.changed
    }
}
