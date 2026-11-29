//! Names reactive primitives after the identifier they are declared as, for the dev and observe
//! runtimes: `createSignal(0)` becomes `createSignal(0, { name: "count" })`.
//!
//! An explicit name is never overridden. With a location base, the options literal also carries
//! `loc`, the call's `file:line:column` (both 1-based), right after `name`, the user's or ours;
//! an explicit `loc` is never overridden either.

use oxc_allocator::{ArenaVec, GetAllocator};
use oxc_ast::{ast::*, builder::AstBuilder};
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::SPAN;
use oxc_str::{Str, format_str};
use oxc_syntax::{node::NodeId, operator::UnaryOperator};
use rustc_hash::FxHashMap;
use solid_kernel::location::line_column;
use solid_semantic::{Needs, OptionsSlot, SourceName};
use solid_syntax::Module;

use crate::{Pass, PassCx};

pub struct SourceNames<'o> {
    /// The path every `loc` starts with: the file relative to the project root. `None` writes no
    /// `loc`.
    pub location_base: Option<&'o str>,
}

impl Pass for SourceNames<'_> {
    fn name(&self) -> &'static str {
        "source-names"
    }

    fn needs(&self) -> Needs {
        Needs::SOURCE_NAMES
    }

    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>) {
        let locations = self.location_base.is_some();
        let edits: FxHashMap<NodeId, Edit<'_>> = cx
            .facts
            .source_names()
            .0
            .iter()
            .filter_map(|site| match site.options {
                OptionsSlot::Missing { call, pad } => Some((
                    call,
                    Edit {
                        site,
                        name_at: None,
                        add_loc: locations,
                        pad,
                    },
                )),
                OptionsSlot::Literal {
                    object,
                    name_at,
                    has_loc,
                } => {
                    let add_loc = locations && !has_loc;
                    (name_at.is_none() || add_loc).then_some((
                        object,
                        Edit {
                            site,
                            name_at,
                            add_loc,
                            pad: 0,
                        },
                    ))
                }
            })
            .collect();
        if edits.is_empty() {
            return;
        }
        let mut rewriter = Rewriter {
            edits,
            ast: &cx.ast,
            source: module.source(),
            location_base: self.location_base.unwrap_or_default(),
        };
        rewriter.visit_program(&mut module.program);
        cx.mark_changed();
    }
}

/// What to add for one site, keyed by the call (no options yet) or the options literal.
struct Edit<'f> {
    site: &'f SourceName,
    /// The user's `name` property; `None` adds ours.
    name_at: Option<u32>,
    add_loc: bool,
    /// `void 0` fillers before an appended options literal.
    pad: u32,
}

struct Rewriter<'a, 'f> {
    edits: FxHashMap<NodeId, Edit<'f>>,
    ast: &'f AstBuilder<'a>,
    source: &'a str,
    location_base: &'f str,
}

impl<'a> Rewriter<'a, '_> {
    fn property(&self, key: &'static str, value: Str<'a>) -> ObjectPropertyKind<'a> {
        ObjectPropertyKind::new_object_property(
            SPAN,
            PropertyKind::Init,
            PropertyKey::new_static_identifier(SPAN, key, self.ast),
            Expression::new_string_literal(SPAN, value, None, self.ast),
            false,
            false,
            self.ast,
        )
    }

    fn name(&self, site: &SourceName) -> ObjectPropertyKind<'a> {
        self.property("name", Str::from_str_in(&site.name, self.ast))
    }

    /// The call's start, `createSignal(`, as a stack frame would point at it.
    fn loc(&self, site: &SourceName) -> ObjectPropertyKind<'a> {
        let (line, column) = line_column(self.source, site.call_start);
        let base = self.location_base;
        let column = column + 1;
        self.property(
            "loc",
            format_str!(self.ast.allocator(), "{base}:{line}:{column}"),
        )
    }
}

impl<'a> VisitMut<'a> for Rewriter<'a, '_> {
    fn visit_call_expression(&mut self, call: &mut CallExpression<'a>) {
        if let Some(edit) = self.edits.remove(&call.node_id()) {
            for _ in 0..edit.pad {
                let zero = Expression::new_numeric_literal(SPAN, 0.0, None, self.ast);
                let void =
                    Expression::new_unary_expression(SPAN, UnaryOperator::Void, zero, self.ast);
                call.arguments.push(Argument::from(void));
            }
            let mut properties = ArenaVec::from_array_in([self.name(edit.site)], self.ast);
            if edit.add_loc {
                properties.push(self.loc(edit.site));
            }
            call.arguments
                .push(Argument::from(Expression::new_object_expression(
                    SPAN, properties, self.ast,
                )));
        }
        walk_mut::walk_call_expression(self, call);
    }

    fn visit_object_expression(&mut self, object: &mut ObjectExpression<'a>) {
        if let Some(edit) = self.edits.remove(&object.node_id()) {
            let name_at = match edit.name_at {
                Some(at) => at as usize,
                None => {
                    object.properties.push(self.name(edit.site));
                    object.properties.len() - 1
                }
            };
            // Right after `name`, so the literal reads `name, loc` wherever the name is.
            if edit.add_loc {
                object.properties.insert(name_at + 1, self.loc(edit.site));
            }
        }
        walk_mut::walk_object_expression(self, object);
    }
}
