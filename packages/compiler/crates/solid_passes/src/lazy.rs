//! Appends `"__SOLID_LAZY_MODULE__:<specifier>"` to `lazy`, `lazyModule` and `clientOnly` calls,
//! for the bundler plugin to resolve into a module URL. The prefix is a frozen contract with
//! `@solidjs/vite-plugin`.
//!
//! `lazy` and `clientOnly` take an options bag second, so the placeholder goes third, after a
//! `void 0` when the call has no options. `lazyModule` takes none: the placeholder goes second.

use oxc_ast::ast::*;
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::SPAN;
use oxc_str::Str;
use oxc_syntax::{node::NodeId, operator::UnaryOperator};
use rustc_hash::FxHashMap;
use solid_semantic::{LazySite, Needs};
use solid_syntax::Module;

use crate::{Pass, PassCx};

pub const PLACEHOLDER_PREFIX: &str = "__SOLID_LAZY_MODULE__:";

pub struct Lazy;

impl Pass for Lazy {
    fn name(&self) -> &'static str {
        "lazy"
    }

    fn needs(&self) -> Needs {
        Needs::LAZY
    }

    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>) {
        let sites = &cx.facts.lazy().0;
        if sites.is_empty() {
            return;
        }
        let mut rewriter = Rewriter {
            sites: sites.iter().map(|site| (site.call, site)).collect(),
            ast: &cx.ast,
        };
        rewriter.visit_program(&mut module.program);
        cx.mark_changed();
    }
}

struct Rewriter<'a, 'f> {
    sites: FxHashMap<NodeId, &'f LazySite>,
    ast: &'f oxc_ast::builder::AstBuilder<'a>,
}

impl<'a> VisitMut<'a> for Rewriter<'a, '_> {
    fn visit_call_expression(&mut self, call: &mut CallExpression<'a>) {
        if let Some(site) = self.sites.remove(&call.node_id()) {
            if site.pad_options {
                let zero = Expression::new_numeric_literal(SPAN, 0.0, None, self.ast);
                let void =
                    Expression::new_unary_expression(SPAN, UnaryOperator::Void, zero, self.ast);
                call.arguments.push(Argument::from(void));
            }
            let value = Str::from_strs_array_in([PLACEHOLDER_PREFIX, &site.specifier], self.ast);
            call.arguments
                .push(Argument::StringLiteral(StringLiteral::boxed(
                    SPAN, value, None, self.ast,
                )));
        }
        walk_mut::walk_call_expression(self, call);
    }
}
