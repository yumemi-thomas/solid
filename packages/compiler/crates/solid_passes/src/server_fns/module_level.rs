//! A module that starts with the directive. Each export's evaluated value is the server
//! function: the server build registers the binding's terminal initializer whole
//! (`export const x = withValidation(schema, fn)` registers the wrapper's return), and the
//! client build is nothing but reference exports, so no server code reaches the browser.

use oxc_allocator::{TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_span::SPAN;
use oxc_str::{Ident, Str};
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
use solid_semantic::server::{Binding, ModuleExports};

use super::{Rewrite, ServerFunction, bubble};

fn variable_declaration<'s, 'a>(
    statement: &'s mut Statement<'a>,
) -> Option<&'s mut VariableDeclaration<'a>> {
    match statement {
        Statement::VariableDeclaration(declaration) => Some(declaration),
        Statement::ExportDeclaration(export) => match &mut export.declaration {
            Declaration::VariableDeclaration(declaration) => Some(declaration),
            _ => None,
        },
        _ => None,
    }
}

fn unwrap_expression_mut<'e, 'a>(expression: &'e mut Expression<'a>) -> &'e mut Expression<'a> {
    match expression {
        Expression::TSAsExpression(inner) => unwrap_expression_mut(&mut inner.expression),
        Expression::TSSatisfiesExpression(inner) => unwrap_expression_mut(&mut inner.expression),
        Expression::TSNonNullExpression(inner) => unwrap_expression_mut(&mut inner.expression),
        Expression::TSTypeAssertion(inner) => unwrap_expression_mut(&mut inner.expression),
        Expression::TSInstantiationExpression(inner) => {
            unwrap_expression_mut(&mut inner.expression)
        }
        other => other,
    }
}

impl Rewrite<'_, '_, '_, '_> {
    fn exports_of(exports: &ModuleExports, index: usize) -> Vec<String> {
        exports
            .exported
            .iter()
            .filter(|(_, binding)| *binding == index)
            .map(|(name, _)| name.clone())
            .collect()
    }
}

/// The function's name: its own, or the generated default binding's.
fn binding_name<'n>(name: Option<&'n str>, default: Option<Ident<'n>>) -> &'n str {
    name.or(default.map(|name| name.as_str()))
        .expect("only the generated default binding is unnamed")
}

pub(super) fn server<'a>(
    rewrite: &mut Rewrite<'_, '_, '_, 'a>,
    program: &mut Program<'a>,
    exports: &ModuleExports,
) {
    let ast = rewrite.ast;
    let default_name = exports
        .synthesizes_default
        .then(|| rewrite.names.fresh("defaultExport", ast));
    let top = bubble::bubble_top_level(program, ast, default_name);
    let mut declarators: FxHashMap<NodeId, (usize, usize)> = FxHashMap::default();
    for (index, statement) in program.body.iter_mut().enumerate() {
        if let Some(declaration) = variable_declaration(statement) {
            for (position, declarator) in declaration.declarations.iter().enumerate() {
                declarators.insert(declarator.node_id(), (index, position));
            }
        }
    }
    // Registrations go above the binding's statement, in call order.
    let mut registrations: Vec<(usize, Statement<'a>)> = Vec::with_capacity(exports.bindings.len());
    for (index, binding) in exports.bindings.iter().enumerate() {
        let name = binding_name(binding.name.as_deref(), default_name).to_owned();
        let id = rewrite.id(&name, binding.ordinal);
        let (statement, position) = match binding.binding {
            Binding::Variable(node) => declarators[&node],
            Binding::Function(function) => (top.hoisted[&function], 0),
            Binding::DefaultExport => (top.default_export.expect("bubbled").1, 0),
        };
        let declarator = variable_declaration(&mut program.body[statement])
            .and_then(|declaration| declaration.declarations.get_mut(position))
            .expect("a traced binding is a top-level declarator");
        let value = unwrap_expression_mut(
            declarator
                .init
                .as_mut()
                .expect("traced bindings are initialized"),
        );
        let registration = rewrite.register(&id, &name, value);
        registrations.push((statement, registration));
        rewrite.functions.push(ServerFunction {
            id,
            name,
            exports: Rewrite::exports_of(exports, index),
        });
    }
    if registrations.is_empty() {
        return;
    }
    // Each statement takes its registrations in call order (a stable sort keeps it).
    registrations.sort_by_key(|(statement, _)| *statement);
    let body = program.body.take_in(ast);
    let mut statements = ArenaVec::with_capacity_in(body.len() + registrations.len(), ast);
    let mut registrations = registrations.into_iter().peekable();
    for (index, statement) in body.into_iter().enumerate() {
        statements.extend(
            std::iter::from_fn(|| registrations.next_if(|(at, _)| *at == index))
                .map(|(_, registration)| registration),
        );
        statements.push(statement);
    }
    program.body = statements;
}

pub(super) fn client<'a>(
    rewrite: &mut Rewrite<'_, '_, '_, 'a>,
    program: &mut Program<'a>,
    exports: &ModuleExports,
) {
    let ast = rewrite.ast;
    // Bubbling would name the anonymous default export before anything else is generated.
    let default_name = exports
        .synthesizes_default
        .then(|| rewrite.names.fresh("defaultExport", ast));
    let mut ids = Vec::with_capacity(exports.bindings.len());
    for (index, binding) in exports.bindings.iter().enumerate() {
        let name = binding_name(binding.name.as_deref(), default_name).to_owned();
        let id = rewrite.id(&name, binding.ordinal);
        ids.push((id.clone(), name.clone()));
        rewrite.functions.push(ServerFunction {
            id,
            name,
            exports: Rewrite::exports_of(exports, index),
        });
    }

    // Nothing of the module survives: every export becomes a reference.
    program.body = ArenaVec::new_in(ast);
    let mut locals: Vec<Option<Ident<'a>>> = vec![None; exports.bindings.len()];
    let mut declarators = ArenaVec::new_in(ast);
    let mut specifiers = ArenaVec::with_capacity_in(exports.exported.len(), ast);
    for (exported, index) in &exports.exported {
        let local = match locals[*index] {
            Some(local) => local,
            None => {
                let local = rewrite.names.fresh("fn", ast);
                let (id, name) = &ids[*index];
                let reference = rewrite.reference(id, name);
                declarators.push(VariableDeclarator::new(
                    SPAN,
                    BindingPattern::new_binding_identifier(SPAN, local, ast),
                    None,
                    Some(reference),
                    false,
                    ast,
                ));
                locals[*index] = Some(local);
                local
            }
        };
        // Babel exported each one under a string literal name: `export { fn_1 as "name" }`.
        specifiers.push(ExportSpecifier::new(
            SPAN,
            ModuleExportName::new_identifier_reference(SPAN, local, ast),
            ModuleExportName::new_string_literal(SPAN, Str::from_str_in(exported, ast), None, ast),
            ImportOrExportKind::Value,
            ast,
        ));
    }
    if !declarators.is_empty() {
        program
            .body
            .push(Statement::VariableDeclaration(VariableDeclaration::boxed(
                SPAN,
                VariableDeclarationKind::Const,
                declarators,
                false,
                ast,
            )));
    }
    if !specifiers.is_empty() {
        program.body.push(Statement::ExportNamedDeclaration(
            ExportNamedDeclaration::boxed(SPAN, specifiers, ImportOrExportKind::Value, ast),
        ));
    }
}
