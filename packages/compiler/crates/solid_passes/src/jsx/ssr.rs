//! The JSX pass for SSR output: lays out every root with the [`SsrEmitter`], then builds and
//! splices each at its site, declares the temps of the roots lowered in expressions where
//! Babel's `Scope.push` puts them, and prepends the helper imports and template declarations.
//!
//! The SSR transform's walk also changes code around the roots, which the splicer repeats: a
//! class property arrow's expression body becomes a block (`() => { return value; }`), JSX or
//! not, and a scope that declares temps gets one `var` at its top.

use oxc_allocator::{TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::GetSpan;
use oxc_syntax::node::NodeId;
use oxc_syntax::scope::ScopeFlags;
use solid_emit_ssr::{Layout, Refusal, SsrEmitter, SsrOptions, build_node, build_prelude};
use solid_kernel::{Imports, Names};
use solid_plan::{Plans, RootKey};
use solid_syntax::Module;

use crate::PassCx;

pub(super) fn run<'a>(options: &SsrOptions<'_>, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>) {
    let plans = cx.plans.expect("the jsx pass reads the plans");
    let emitter = SsrEmitter::new(options);
    let taken = cx.facts.taken_names();
    let is_taken = |name: &str| taken.contains(name);
    let mut names = Names::new(&is_taken);
    let mut imports = Imports::default();
    let source = module.source();
    let layout = match emitter.layout(&module.program, plans, &mut names, &mut imports, source) {
        Ok(layout) => layout,
        Err(Refusal::Unsupported(unsupported)) => {
            cx.unsupported = Some(unsupported);
            return;
        }
        Err(Refusal::Error(error)) => {
            cx.diagnostics.push(error);
            return;
        }
    };

    let mut splicer = Splicer {
        ast: &cx.ast,
        plans,
        layout: &layout,
        frames: Vec::new(),
        program_vars: Vec::new(),
        callees: Vec::new(),
        spliced: 0,
    };
    splicer.visit_program(&mut module.program);
    debug_assert_eq!(splicer.spliced, plans.roots.len(), "every root is spliced");

    let program_vars = splicer.program_vars();
    let prelude = build_prelude(&cx.ast, &imports, &layout, &program_vars);
    if !prelude.is_empty() {
        let body = &mut module.program.body;
        let mut statements = ArenaVec::with_capacity_in(prelude.len() + body.len(), &cx.ast);
        statements.extend(prelude);
        statements.extend(body.drain(..));
        *body = statements;
    }
    cx.mark_changed();
}

/// The scopes Babel's `Scope.push` tells apart when it declares a temp.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// A function's or block-bodied arrow's body.
    FunctionBody,
    /// An expression-bodied arrow: its body becomes a block, unless the arrow is called in place
    /// and takes the temps as parameters.
    ArrowExpression,
    /// A block statement, a loop (its body becomes a block) or a class static block.
    Block,
    /// A switch statement: its temps go to the enclosing function.
    Switch,
    /// A function's parameters: their temps go outside the function.
    Params,
    /// A class property arrow's expression body, which becomes a block anyway.
    Field,
}

/// A scope being walked, and the temps it declares: each root's, by the order the root was
/// lowered in (the order legacy pushed them).
struct Frame<'f> {
    scope: Scope,
    names: Vec<(usize, &'f [String])>,
}

struct Splicer<'a, 'f> {
    ast: &'f AstBuilder<'a>,
    #[allow(dead_code)]
    plans: &'f Plans,
    layout: &'f Layout,
    frames: Vec<Frame<'f>>,
    /// The temps declared at the top of the program.
    program_vars: Vec<(usize, &'f [String])>,
    /// The functions called in place being walked, by node.
    callees: Vec<NodeId>,
    spliced: usize,
}

impl<'a, 'f> Splicer<'a, 'f> {
    /// Builds the root `expression` is, if it is one.
    fn take(&mut self, expression: &Expression<'a>) -> Option<solid_emit_ssr::Built<'a>> {
        let node = match expression {
            Expression::JSXElement(element) => element.node_id(),
            Expression::JSXFragment(fragment) => fragment.node_id(),
            _ => return None,
        };
        let layout = self.layout.roots.get(&RootKey::Jsx(node))?;
        self.spliced += 1;
        Some(build_node(self.ast, layout))
    }

    fn enter(&mut self, scope: Scope) {
        self.frames.push(Frame {
            scope,
            names: Vec::new(),
        });
    }

    /// Leaves a scope: the names it declares, in the order legacy pushed them.
    fn leave(&mut self) -> Vec<&'f str> {
        let frame = self.frames.pop().expect("entered");
        ordered(frame.names)
    }

    /// Declares a root's temps (`order` is when the root was lowered) where Babel's `Scope.push`
    /// puts them: the innermost block-like scope, outside a function for its parameters, the
    /// enclosing function for a switch, else the program.
    #[allow(dead_code)]
    fn declare(&mut self, order: usize, names: &'f [String]) {
        let mut index = self.frames.len();
        while index > 0 {
            index -= 1;
            match self.frames[index].scope {
                Scope::Params => {}
                Scope::Switch => {
                    let target = self.frames[..index].iter().rposition(|frame| {
                        matches!(
                            frame.scope,
                            Scope::FunctionBody | Scope::ArrowExpression | Scope::Field
                        )
                    });
                    match target {
                        Some(target) => self.frames[target].names.push((order, names)),
                        None => self.program_vars.push((order, names)),
                    }
                    return;
                }
                Scope::FunctionBody | Scope::ArrowExpression | Scope::Block | Scope::Field => {
                    self.frames[index].names.push((order, names));
                    return;
                }
            }
        }
        self.program_vars.push((order, names));
    }

    fn program_vars(&mut self) -> Vec<&'f str> {
        ordered(std::mem::take(&mut self.program_vars))
    }

    /// Unshifts `var <names>;` into a statement list.
    fn unshift(&self, statements: &mut ArenaVec<'a, Statement<'a>>, names: &[&str]) {
        if let Some(declaration) = solid_emit_ssr::build::bare_vars(self.ast, names) {
            statements.insert(0, declaration);
        }
    }

    /// Declares a loop scope's temps in its body, which becomes a block.
    fn unshift_into_loop(&self, body: &mut Statement<'a>, names: &[&str]) {
        let Some(declaration) = solid_emit_ssr::build::bare_vars(self.ast, names) else {
            return;
        };
        if let Statement::BlockStatement(block) = body {
            block.body.insert(0, declaration);
            return;
        }
        let span = body.span();
        let original = body.take_in(self.ast);
        let mut statements = ArenaVec::with_capacity_in(2, self.ast);
        statements.push(declaration);
        statements.push(original);
        *body = Statement::BlockStatement(BlockStatement::boxed(span, statements, self.ast));
    }
}

/// The names of a scope's roots, in the order they were lowered.
fn ordered(mut roots: Vec<(usize, &[String])>) -> Vec<&str> {
    roots.sort_by_key(|(order, _)| *order);
    roots
        .into_iter()
        .flat_map(|(_, names)| names.iter().map(String::as_str))
        .collect()
}

/// `return value;` as a function body, every node spanned `span`.
fn return_body<'a>(
    ast: &AstBuilder<'a>,
    span: oxc_span::Span,
    mut statements: ArenaVec<'a, Statement<'a>>,
    value: Expression<'a>,
) -> ArenaBox<'a, FunctionBody<'a>> {
    statements.push(Statement::new_return_statement(span, Some(value), ast));
    FunctionBody::boxed(span, ArenaVec::new_in(ast), statements, ast)
}

type ArenaBox<'a, T> = oxc_allocator::Box<'a, T>;

impl<'a> VisitMut<'a> for Splicer<'a, '_> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        if let Expression::CallExpression(call) = expression {
            // Babel's `Scope.push` gives an arrow called in place its temps as parameters.
            let callee = match &call.callee {
                Expression::ArrowFunctionExpression(arrow)
                    if call.arguments.len() <= arrow.params.items.len() =>
                {
                    Some(arrow.node_id())
                }
                Expression::FunctionExpression(function)
                    if function.id.is_none()
                        && call.arguments.len() <= function.params.items.len() =>
                {
                    Some(function.node_id())
                }
                _ => None,
            };
            if let Some(callee) = callee {
                self.callees.push(callee);
                walk_mut::walk_expression(self, expression);
                self.callees.pop();
                return;
            }
        }
        if let Some(built) = self.take(expression) {
            *expression = built.value;
            return;
        }
        walk_mut::walk_expression(self, expression);
    }

    fn visit_function(&mut self, function: &mut Function<'a>, _flags: ScopeFlags) {
        self.enter(Scope::Params);
        self.visit_formal_parameters(&mut function.params);
        self.leave();
        self.enter(Scope::FunctionBody);
        if let Some(body) = &mut function.body {
            self.visit_function_body(body);
        }
        let names = self.leave();
        if let Some(body) = &mut function.body {
            self.unshift(&mut body.statements, &names);
        }
    }

    fn visit_arrow_function_expression(&mut self, arrow: &mut ArrowFunctionExpression<'a>) {
        self.enter(Scope::Params);
        self.visit_formal_parameters(&mut arrow.params);
        self.leave();
        let expression = arrow.is_expression();
        self.enter(if expression {
            Scope::ArrowExpression
        } else {
            Scope::FunctionBody
        });
        self.visit_arrow_function_body(&mut arrow.body);
        let names = self.leave();
        if names.is_empty() {
            return;
        }
        if expression && self.callees.contains(&arrow.node_id()) {
            let span = arrow.span;
            for name in names {
                let pattern = BindingPattern::new_binding_identifier(
                    span,
                    oxc_str::Ident::from_str_in(name, self.ast),
                    self.ast,
                );
                arrow.params.items.push(FormalParameter::new(
                    span,
                    ArenaVec::new_in(self.ast),
                    pattern,
                    None,
                    None,
                    false,
                    None,
                    false,
                    false,
                    self.ast,
                ));
            }
            return;
        }
        if let Some(value) = arrow.get_expression_mut() {
            // Babel's `ensureBlock`: `() => value` becomes `{ var …; return value; }`.
            let span = value.span();
            let value = value.take_in(self.ast);
            let mut statements = ArenaVec::with_capacity_in(2, self.ast);
            statements.extend(solid_emit_ssr::build::bare_vars(self.ast, &names));
            arrow.body =
                ArrowFunctionBody::FunctionBody(return_body(self.ast, span, statements, value));
        } else if let ArrowFunctionBody::FunctionBody(body) = &mut arrow.body {
            self.unshift(&mut body.statements, &names);
        }
    }

    fn visit_block_statement(&mut self, block: &mut BlockStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_block_statement(self, block);
        let names = self.leave();
        self.unshift(&mut block.body, &names);
    }

    fn visit_static_block(&mut self, block: &mut StaticBlock<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_static_block(self, block);
        let names = self.leave();
        self.unshift(&mut block.body, &names);
    }

    fn visit_switch_statement(&mut self, statement: &mut SwitchStatement<'a>) {
        self.enter(Scope::Switch);
        walk_mut::walk_switch_statement(self, statement);
        self.leave();
    }

    fn visit_for_statement(&mut self, statement: &mut ForStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_for_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    fn visit_for_in_statement(&mut self, statement: &mut ForInStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_for_in_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    fn visit_for_of_statement(&mut self, statement: &mut ForOfStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_for_of_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    fn visit_while_statement(&mut self, statement: &mut WhileStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_while_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    fn visit_do_while_statement(&mut self, statement: &mut DoWhileStatement<'a>) {
        self.enter(Scope::Block);
        walk_mut::walk_do_while_statement(self, statement);
        let names = self.leave();
        self.unshift_into_loop(&mut statement.body, &names);
    }

    /// `lower_class_field_value`: an arrow's expression body is walked as the arrow's scope and
    /// becomes a block, its temps declared there; an arrow's block body is left to the walk of
    /// the code after the class (it holds no root of this walk); the key and decorators are not
    /// walked.
    fn visit_property_definition(&mut self, property: &mut PropertyDefinition<'a>) {
        let span = property.span;
        match &mut property.value {
            Some(Expression::ArrowFunctionExpression(arrow)) if arrow.is_expression() => {
                self.enter(Scope::Field);
                let value = arrow.get_expression_mut().expect("an expression body");
                self.visit_expression(value);
                let names = self.leave();
                let value = value.take_in(self.ast);
                let mut statements = ArenaVec::with_capacity_in(2, self.ast);
                statements.extend(solid_emit_ssr::build::bare_vars(self.ast, &names));
                arrow.body =
                    ArrowFunctionBody::FunctionBody(return_body(self.ast, span, statements, value));
            }
            Some(value) => self.visit_expression(value),
            None => {}
        }
    }
}
