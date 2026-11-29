//! Bubbling: a named function declaration becomes `const f = function f() {}` at the top of its
//! statement list, so exports keep working and extraction only meets expressions. Each list
//! holds its hoisted declarations last to first (Babel unshifted them one by one).
//! `export function f` leaves `export { f }` in its place, `export default function f` leaves
//! `export default f`.

use oxc_allocator::{TakeIn, Vec as ArenaVec};
use oxc_ast::{ast::*, builder::AstBuilder};
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::SPAN;
use oxc_syntax::{node::NodeId, scope::ScopeFlags};
use rustc_hash::FxHashMap;
use solid_semantic::server::bubbled;

use super::{export_name, function_to_const};

/// A hoisted declaration, and what (if anything) it leaves where it was.
fn hoist<'a>(statement: Statement<'a>, ast: &AstBuilder<'a>) -> (Box<'a>, Option<Statement<'a>>) {
    match statement {
        Statement::FunctionDeclaration(function) => (function, None),
        Statement::ExportDeclaration(export) => {
            let Declaration::FunctionDeclaration(function) = export.unbox().declaration else {
                unreachable!("only function declarations are hoisted");
            };
            let name = function
                .id
                .as_ref()
                .expect("hoisted functions are named")
                .name;
            (function, Some(export_name(name, ast)))
        }
        Statement::ExportDefaultDeclaration(mut export) => {
            let ExportDefaultDeclarationKind::FunctionDeclaration(function) =
                export.declaration.take_in(ast)
            else {
                unreachable!("only function declarations are hoisted");
            };
            let name = function
                .id
                .as_ref()
                .expect("hoisted functions are named")
                .name;
            export.declaration = ExportDefaultDeclarationKind::new_identifier(SPAN, name, ast);
            (function, Some(Statement::ExportDefaultDeclaration(export)))
        }
        _ => unreachable!("only function declarations are hoisted"),
    }
}

type Box<'a> = oxc_allocator::Box<'a, Function<'a>>;

/// Bubbles every statement list of the program, function bodies included.
pub(super) fn bubble_declarations<'a>(program: &mut Program<'a>, ast: &AstBuilder<'a>) {
    Bubbler { ast }.visit_program(program);
}

struct Bubbler<'b, 'a> {
    ast: &'b AstBuilder<'a>,
}

impl<'a> VisitMut<'a> for Bubbler<'_, 'a> {
    fn visit_statements(&mut self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        if !statements
            .iter()
            .any(|statement| bubbled(statement).is_some())
        {
            for statement in statements.iter_mut() {
                self.visit_statement(statement);
            }
            return;
        }
        let ast = self.ast;
        let mut hoisted = Vec::new();
        let mut rest = Vec::with_capacity(statements.len());
        for mut statement in statements.take_in(ast) {
            if bubbled(&statement).is_some() {
                let (mut function, left) = hoist(statement, ast);
                walk_mut::walk_function(self, &mut function, ScopeFlags::Function);
                hoisted.push(function_to_const(function, ast));
                rest.extend(left);
            } else {
                self.visit_statement(&mut statement);
                rest.push(statement);
            }
        }
        statements.reserve(hoisted.len() + rest.len());
        statements.extend(hoisted.into_iter().rev());
        statements.extend(rest);
    }
}

/// Where module-level bubbling put the bindings it made.
pub(super) struct TopLevel<'a> {
    /// The statement index of each hoisted function's `const`, by the function's id.
    pub hoisted: FxHashMap<NodeId, usize>,
    /// The generated default-export binding and its statement index.
    pub default_export: Option<(oxc_str::Ident<'a>, usize)>,
}

/// Bubbles the top-level declarations only, and gives an anonymous default export a binding
/// (`const defaultExport_1 = <value>; export default defaultExport_1;`) so it is registered
/// like every other export.
pub(super) fn bubble_top_level<'a>(
    program: &mut Program<'a>,
    ast: &AstBuilder<'a>,
    default_name: Option<oxc_str::Ident<'a>>,
) -> TopLevel<'a> {
    let mut hoisted = Vec::new();
    let mut rest = Vec::with_capacity(program.body.len());
    let mut default_export = None;
    for statement in program.body.take_in(ast) {
        if bubbled(&statement).is_some() {
            let (function, left) = hoist(statement, ast);
            hoisted.push(function);
            rest.extend(left);
            continue;
        }
        match statement {
            Statement::ExportDefaultDeclaration(mut export)
                if solid_semantic::server::synthesizes_default(&export) =>
            {
                let name = default_name.expect("a synthesized default export has a name");
                let value = match export.declaration.take_in(ast) {
                    ExportDefaultDeclarationKind::FunctionDeclaration(mut function) => {
                        function.r#type = FunctionType::FunctionExpression;
                        function.declare = false;
                        function.type_parameters = None;
                        function.return_type = None;
                        Expression::FunctionExpression(function)
                    }
                    value => value.into_expression(),
                };
                default_export = Some((name, rest.len()));
                rest.push(super::const_statement(ast, name, value));
                export.declaration = ExportDefaultDeclarationKind::new_identifier(SPAN, name, ast);
                rest.push(Statement::ExportDefaultDeclaration(export));
            }
            statement => rest.push(statement),
        }
    }
    let count = hoisted.len();
    let mut positions = FxHashMap::with_capacity_and_hasher(count, Default::default());
    program.body.reserve(count + rest.len());
    for (index, function) in hoisted.into_iter().rev().enumerate() {
        positions.insert(function.node_id(), index);
        program.body.push(function_to_const(function, ast));
    }
    program.body.extend(rest);
    TopLevel {
        hoisted: positions,
        default_export: default_export.map(|(name, index)| (name, index + count)),
    }
}
