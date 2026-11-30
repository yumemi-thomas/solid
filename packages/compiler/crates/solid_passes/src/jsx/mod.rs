//! The JSX pass: lowers every JSX root to the output mode's code.
//!
//! Every decision was made before this pass runs: the plans (`solid_plan::build`) on the
//! untouched tree, and the emitter's layout, computed here in the order legacy lowers roots
//! ([`solid_plan::traverse`]) with one shared `Names` and `Imports` before anything changes.
//! Only then are the roots built and spliced into the tree, each at its site (a nested root
//! when the expression holding it is moved into its parent's output), and the helper imports
//! and template declarations prepended.
//!
//! If the emitter refuses a module, nothing changes: the pass records why in
//! [`PassCx::unsupported`] (or reports the compile error) and returns.

use solid_emit_dom::{DomEmitter, DomOptions, DynamicOptions, UniversalOptions};
use solid_emit_ssr::SsrOptions;
use solid_semantic::Needs;
use solid_syntax::Module;

use crate::{Pass, PassCx};

mod dom;
mod ssr;

/// The output mode, with its options.
pub enum Generate<'o> {
    Dom(DomOptions<'o>),
    Ssr(SsrOptions<'o>),
    Universal(UniversalOptions<'o>),
    Dynamic(DynamicOptions<'o>),
}

pub struct Jsx<'o> {
    pub generate: Generate<'o>,
}

impl Pass for Jsx<'_> {
    fn name(&self) -> &'static str {
        "jsx"
    }

    fn needs(&self) -> Needs {
        Needs::JSX
            | Needs::STATIC_VALUES
            | Needs::TAKEN_NAMES
            | Needs::BUILTIN_SHADOWING
            | Needs::SHOW
            | Needs::PLANS
    }

    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>) {
        match &self.generate {
            Generate::Dom(options) => dom::run(options, module, cx),
            Generate::Ssr(options) => ssr::run(options, module, cx),
            // Universal output shares the DOM's lowering and splicer.
            Generate::Universal(options) => {
                let shared = options.shared();
                dom::splice(&DomEmitter::universal(&shared), module, cx);
            }
            // Each element by its renderer, under the universal transform's walk.
            Generate::Dynamic(options) => {
                let emitter = DomEmitter::dynamic(&options.dom, options.module_name);
                dom::splice(&emitter, module, cx);
            }
        }
    }
}

/// Re-attaches each coverage pragma to the start of its run, which the `children` getter it
/// guards takes as its span (`solid_plan::Coverage`); a run no getter takes prints nowhere.
fn anchor_coverage_pragmas(module: &mut Module<'_>, plans: &solid_plan::Plans) {
    let anchors = &plans.coverage.anchors;
    if anchors.is_empty() {
        return;
    }
    for comment in module.program.comments.iter_mut() {
        if let Some(&anchor) = anchors.get(&comment.span.start) {
            comment.attached_to = anchor;
            comment.position = oxc_ast::ast::CommentPosition::Leading;
        }
    }
}
