//! `"use server"` functions. Two forms:
//!
//! - A function whose body starts with the directive is registered on the server
//!   (`registerServerReference(id, fn)`) and replaced on both sides by a reference
//!   (`createServerReference(id)`). The client build then drops whatever only those bodies used.
//! - A module that starts with the directive turns every export into a server function; its
//!   client build is rebuilt from reference exports alone.
//!
//! The runtime ABI is frozen, and so is the id format, `<name>-<xxhash32(relative path)>`
//! with a `-<ordinal>` for a repeated name. Every decision (sites, names, exports, errors, what
//! may be removed) was made on the untouched tree; this pass only rewrites it.

use oxc_allocator::{Box as ArenaBox, GetAllocator, TakeIn, Vec as ArenaVec};
use oxc_ast::{ast::*, builder::AstBuilder};
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::SPAN;
use oxc_str::{Ident, Str};
use oxc_syntax::node::NodeId;
use rustc_hash::{FxHashMap, FxHashSet};
use solid_kernel::{Diagnostic, Span};
use solid_semantic::{Needs, ServerFacts};
use solid_syntax::Module;

use crate::{Pass, PassCx};

mod bubble;
mod messages;
mod module_level;

/// A runtime import: `import { name as local } from "source"`, or a default import.
pub struct RuntimeImport<'o> {
    pub default: bool,
    pub name: &'o str,
    pub source: &'o str,
}

pub struct ServerFns<'o> {
    /// As the host gave it; error messages start with it.
    pub filename: &'o str,
    pub directive: &'o str,
    pub client: bool,
    /// Development builds pass each function's name to the runtime, for devtools.
    pub dev: bool,
    /// The hex xxHash32 of the root-relative path, the second part of every id.
    pub hash: String,
    /// `registerServerReference`, used on the server.
    pub register: RuntimeImport<'o>,
    /// `createServerReference`, used on both sides.
    pub create: RuntimeImport<'o>,
}

/// One extracted function, for the bundler plugin's manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerFunction {
    pub id: String,
    /// The dotted binding path that names it, or `anonymous`.
    pub name: String,
    /// Export names bound to it (module-level directives only).
    pub exports: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ServerFunctions {
    /// Whether the pass transformed anything; callers keep the original module otherwise.
    pub valid: bool,
    pub functions: Vec<ServerFunction>,
}

/// The direct-`eval` warning, worded as the Babel implementation worded it.
pub const DIRECT_EVAL_WARNING: &str = "server-functions: skipping dead-code elimination for this module because it contains a direct eval() call";

impl Pass for ServerFns<'_> {
    fn name(&self) -> &'static str {
        "server_fns"
    }

    fn needs(&self) -> Needs {
        if self.client {
            Needs::SERVER | Needs::DCE
        } else {
            Needs::SERVER
        }
    }

    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>) {
        // The printed tree is the contract even when nothing is extracted.
        cx.mark_changed();
        let server = cx.facts.server();
        if let Some(error) = &server.error {
            let message = messages::error(error, module.source(), self.filename, self.directive);
            cx.diagnostics.push(Diagnostic::error(
                "solid/server-function",
                Span::default(),
                message,
            ));
            return;
        }
        // A builder of its own, so the tree can be rebuilt while `cx` records the results.
        let ast = &AstBuilder::new(cx.ast.allocator());
        let mut rewrite = Rewrite {
            pass: self,
            ast,
            names: UniqueNames {
                taken: &server.taken,
                generated: FxHashSet::default(),
            },
            imports: RuntimeImports::default(),
            functions: Vec::new(),
        };
        let program = &mut module.program;
        if let Some(exports) = &server.module {
            program
                .directives
                .retain(|entry| entry.expression.value != self.directive);
            if self.client {
                module_level::client(&mut rewrite, program, exports);
            } else {
                module_level::server(&mut rewrite, program, exports);
            }
        } else {
            rewrite.function_level(program, server);
        }
        rewrite.imports.prepend_to(program, ast);
        let functions = rewrite.functions;
        let replaced = functions.len();
        cx.server_functions = ServerFunctions {
            valid: server.module.is_some() || replaced > 0,
            functions,
        };
        if let (Some(dce), Some(create)) = (cx.facts.dce(), rewrite.imports.create_local) {
            if dce.orphans.is_empty() {
                return;
            }
            if dce.direct_eval {
                if self.dev {
                    cx.diagnostics.push(Diagnostic::warning(
                        "solid/server-function-eval",
                        Span::default(),
                        DIRECT_EVAL_WARNING,
                    ));
                }
                return;
            }
            crate::dce::remove_orphans(
                program,
                ast,
                &cx.facts.scoping,
                dce,
                crate::dce::Generated {
                    name: create.as_str(),
                    reads: u32::try_from(replaced).unwrap_or(u32::MAX),
                },
            );
        }
    }
}

/// Babel's `generateUniqueName`: `name_1`, `name_2`, ... skipping the file's names and the
/// names already generated.
struct UniqueNames<'f> {
    taken: &'f FxHashSet<String>,
    generated: FxHashSet<String>,
}

impl UniqueNames<'_> {
    fn fresh<'a>(&mut self, base: &str, ast: &AstBuilder<'a>) -> Ident<'a> {
        let mut counter = 1u32;
        loop {
            let candidate = format!("{base}_{counter}");
            if !self.taken.contains(&candidate) && !self.generated.contains(&candidate) {
                let name = Ident::from_str_in(&candidate, ast);
                self.generated.insert(candidate);
                return name;
            }
            counter += 1;
        }
    }
}

#[derive(Clone, Copy)]
enum Runtime {
    Register,
    Create,
}

/// Runtime imports, deduplicated by `source[name]` and generated on first use. Babel unshifts
/// each new import to the program front, so a later import prints above an earlier one.
#[derive(Default)]
struct RuntimeImports<'a> {
    locals: Vec<(String, Ident<'a>)>,
    declarations: Vec<Statement<'a>>,
    create_local: Option<Ident<'a>>,
}

impl<'a> RuntimeImports<'a> {
    fn prepend_to(&mut self, program: &mut Program<'a>, ast: &AstBuilder<'a>) {
        if self.declarations.is_empty() {
            return;
        }
        let rest = program.body.take_in(ast);
        program.body.reserve(self.declarations.len() + rest.len());
        program.body.extend(self.declarations.drain(..).rev());
        program.body.extend(rest);
    }
}

struct Rewrite<'p, 'o, 'f, 'a> {
    pass: &'p ServerFns<'o>,
    ast: &'f AstBuilder<'a>,
    names: UniqueNames<'f>,
    imports: RuntimeImports<'a>,
    functions: Vec<ServerFunction>,
}

impl<'a> Rewrite<'_, '_, '_, 'a> {
    fn id(&self, name: &str, ordinal: u32) -> String {
        match ordinal {
            0 => format!("{name}-{}", self.pass.hash),
            ordinal => format!("{name}-{}-{ordinal}", self.pass.hash),
        }
    }

    fn import(&mut self, which: Runtime) -> Ident<'a> {
        let def = match which {
            Runtime::Register => &self.pass.register,
            Runtime::Create => &self.pass.create,
        };
        let imported = if def.default { "default" } else { def.name };
        let key = format!("{}[{imported}]", def.source);
        let local = match self.imports.locals.iter().find(|(seen, _)| *seen == key) {
            Some(&(_, local)) => local,
            None => {
                let ast = self.ast;
                let local = self.names.fresh(imported, ast);
                let binding = BindingIdentifier::new(SPAN, local, ast);
                let specifier = if def.default {
                    ImportDeclarationSpecifier::new_import_default_specifier(SPAN, binding, ast)
                } else {
                    ImportDeclarationSpecifier::new_import_specifier(
                        SPAN,
                        ModuleExportName::new_identifier_name(
                            SPAN,
                            Ident::from_str_in(def.name, ast),
                            ast,
                        ),
                        binding,
                        ImportOrExportKind::Value,
                        ast,
                    )
                };
                self.imports.declarations.push(Statement::ImportDeclaration(
                    ImportDeclaration::boxed(
                        SPAN,
                        Some(ArenaVec::from_value_in(specifier, ast)),
                        StringLiteral::new(SPAN, Str::from_str_in(def.source, ast), None, ast),
                        None,
                        None,
                        ImportOrExportKind::Value,
                        ast,
                    ),
                ));
                self.imports.locals.push((key, local));
                local
            }
        };
        if let Runtime::Create = which {
            self.imports.create_local = Some(local);
        }
        local
    }

    fn string(&self, value: &str) -> Expression<'a> {
        Expression::new_string_literal(SPAN, Str::from_str_in(value, self.ast), None, self.ast)
    }

    fn call(
        &self,
        callee: Ident<'a>,
        arguments: impl IntoIterator<Item = Expression<'a>>,
    ) -> Expression<'a> {
        let ast = self.ast;
        Expression::new_call_expression(
            SPAN,
            Expression::new_identifier(SPAN, callee, ast),
            None,
            ArenaVec::from_iter_in(arguments.into_iter().map(Argument::from), ast),
            false,
            ast,
        )
    }

    /// The trailing devtools label, in development and for named functions only.
    fn dev_name(&self, name: &str) -> Option<Expression<'a>> {
        (self.pass.dev && name != "anonymous").then(|| self.string(name))
    }

    /// `const source = registerServerReference(id, value[, name])`, and the
    /// `createServerReference(source)` that takes the value's place.
    fn register(&mut self, id: &str, name: &str, value: &mut Expression<'a>) -> Statement<'a> {
        let register = self.import(Runtime::Register);
        let source = self.names.fresh("serverFunction", self.ast);
        let create = self.import(Runtime::Create);
        let reference = self.call(create, [Expression::new_identifier(SPAN, source, self.ast)]);
        let value = std::mem::replace(value, reference);
        let arguments = [Some(self.string(id)), Some(value), self.dev_name(name)];
        let registered = self.call(register, arguments.into_iter().flatten());
        const_statement(self.ast, source, registered)
    }

    /// `createServerReference(id[, name])`.
    fn reference(&mut self, id: &str, name: &str) -> Expression<'a> {
        let create = self.import(Runtime::Create);
        let arguments = [Some(self.string(id)), self.dev_name(name)];
        self.call(create, arguments.into_iter().flatten())
    }

    fn function_level(&mut self, program: &mut Program<'a>, server: &ServerFacts) {
        bubble::bubble_declarations(program, self.ast);
        // Names are generated in extraction order: the register import, the
        // `serverFunction_N` binding, then the create import.
        let mut sites: FxHashMap<NodeId, Replacement<'a>> =
            FxHashMap::with_capacity_and_hasher(server.sites.len(), Default::default());
        for site in &server.sites {
            let id = self.id(&site.name, site.ordinal);
            let replacement = if self.pass.client {
                Replacement::Reference(self.reference(&id, &site.name))
            } else {
                let register = self.import(Runtime::Register);
                let source = self.names.fresh("serverFunction", self.ast);
                let create = self.import(Runtime::Create);
                Replacement::Register {
                    register,
                    source,
                    create,
                    dev_name: self.dev_name(&site.name),
                    id: self.string(&id),
                }
            };
            sites.insert(site.function, replacement);
            self.functions.push(ServerFunction {
                id,
                name: site.name.clone(),
                exports: Vec::new(),
            });
        }
        if sites.is_empty() {
            return;
        }
        let mut replacer = Replacer {
            rewrite: self,
            sites,
            registrations: Vec::new(),
        };
        let body = program.body.take_in(replacer.rewrite.ast);
        let mut statements = ArenaVec::with_capacity_in(body.len(), replacer.rewrite.ast);
        for mut statement in body {
            replacer.visit_statement(&mut statement);
            statements.extend(replacer.registrations.drain(..));
            statements.push(statement);
        }
        program.body = statements;
    }
}

enum Replacement<'a> {
    /// Server: register the function above the top-level statement, reference it in place.
    Register {
        register: Ident<'a>,
        source: Ident<'a>,
        create: Ident<'a>,
        dev_name: Option<Expression<'a>>,
        id: Expression<'a>,
    },
    /// Client: the reference alone; the function is dropped.
    Reference(Expression<'a>),
}

struct Replacer<'r, 'p, 'o, 'f, 'a> {
    rewrite: &'r mut Rewrite<'p, 'o, 'f, 'a>,
    sites: FxHashMap<NodeId, Replacement<'a>>,
    /// Registrations for the top-level statement being visited, in visit order.
    registrations: Vec<Statement<'a>>,
}

impl<'a> VisitMut<'a> for Replacer<'_, '_, '_, '_, 'a> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        let function = match expression {
            Expression::ArrowFunctionExpression(arrow) => arrow.node_id(),
            Expression::FunctionExpression(function) => function.node_id(),
            _ => return walk_mut::walk_expression(self, expression),
        };
        let Some(replacement) = self.sites.remove(&function) else {
            return walk_mut::walk_expression(self, expression);
        };
        let ast = self.rewrite.ast;
        match replacement {
            Replacement::Reference(reference) => *expression = reference,
            Replacement::Register {
                register,
                source,
                create,
                dev_name,
                id,
            } => {
                let directive = self.rewrite.pass.directive;
                let body = match expression {
                    Expression::ArrowFunctionExpression(arrow) => arrow.get_function_body_mut(),
                    Expression::FunctionExpression(function) => function.body.as_deref_mut(),
                    _ => None,
                };
                if let Some(body) = body {
                    body.directives
                        .retain(|entry| entry.expression.value != directive);
                }
                let reference = self
                    .rewrite
                    .call(create, [Expression::new_identifier(SPAN, source, ast)]);
                let function = std::mem::replace(expression, reference);
                let arguments = [Some(id), Some(function), dev_name];
                let registered = self.rewrite.call(register, arguments.into_iter().flatten());
                self.registrations
                    .push(const_statement(ast, source, registered));
            }
        }
    }
}

fn const_statement<'a>(
    ast: &AstBuilder<'a>,
    name: Ident<'a>,
    init: Expression<'a>,
) -> Statement<'a> {
    let declarator = VariableDeclarator::new(
        SPAN,
        BindingPattern::new_binding_identifier(SPAN, name, ast),
        None,
        Some(init),
        false,
        ast,
    );
    Statement::VariableDeclaration(VariableDeclaration::boxed(
        SPAN,
        VariableDeclarationKind::Const,
        ArenaVec::from_value_in(declarator, ast),
        false,
        ast,
    ))
}

/// `const f = function f() {}`. A function expression carries no type parameters, return type
/// or `declare` (Babel's `t.functionExpression` dropped them).
fn function_to_const<'a>(
    mut function: ArenaBox<'a, Function<'a>>,
    ast: &AstBuilder<'a>,
) -> Statement<'a> {
    function.r#type = FunctionType::FunctionExpression;
    function.declare = false;
    function.type_parameters = None;
    function.return_type = None;
    let id = function
        .id
        .as_ref()
        .expect("bubbled function declarations are named");
    let (name, symbol) = (id.name, id.symbol_id.get());
    let statement = const_statement(ast, name, Expression::FunctionExpression(function));
    // The `const` binds the symbol the declaration did, so later passes find it by its symbol.
    if let Statement::VariableDeclaration(declaration) = &statement
        && let BindingPattern::BindingIdentifier(binding) = &declaration.declarations[0].id
    {
        binding.symbol_id.set(symbol);
    }
    statement
}

/// `export { name }`.
fn export_name<'a>(name: Ident<'a>, ast: &AstBuilder<'a>) -> Statement<'a> {
    let specifier = ExportSpecifier::new(
        SPAN,
        ModuleExportName::new_identifier_reference(SPAN, name, ast),
        ModuleExportName::new_identifier_name(SPAN, name, ast),
        ImportOrExportKind::Value,
        ast,
    );
    Statement::ExportNamedDeclaration(ExportNamedDeclaration::boxed(
        SPAN,
        ArenaVec::from_value_in(specifier, ast),
        ImportOrExportKind::Value,
        ast,
    ))
}
