//! `lazy(() => import("x"))`, `lazyModule(...)` and `clientOnly(...)` calls the lazy pass annotates
//! with the imported module's specifier.
//!
//! A call qualifies when its callee is spelled `lazy` or `lazyModule` and resolves to a named
//! import from `solid-js`, or is spelled `clientOnly` and resolves to one from `@solidjs/web`;
//! when its first argument is a function whose body is just `import("literal")`; and when it is
//! not annotated yet (`lazy`/`clientOnly`: one or two arguments, `lazyModule`: one).

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_syntax::{node::NodeId, symbol::SymbolId};
use rustc_hash::FxHashSet;

pub struct LazySite {
    pub call: NodeId,
    pub specifier: String,
    /// `lazy`/`clientOnly` without an options bag: `void 0` fills the slot before the specifier.
    pub pad_options: bool,
}

#[derive(Default)]
pub struct LazySites(pub Vec<LazySite>);

pub(crate) fn analyze(program: &Program<'_>, scoping: &Scoping) -> LazySites {
    let mut lazy = FxHashSet::default();
    let mut client_only = FxHashSet::default();
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else {
            continue;
        };
        let set = match import.source.value.as_str() {
            Some("solid-js") => &mut lazy,
            Some("@solidjs/web") => &mut client_only,
            _ => continue,
        };
        for specifier in import.specifiers.iter().flatten() {
            if let ImportDeclarationSpecifier::ImportSpecifier(specifier) = specifier {
                set.insert(specifier.local.symbol_id());
            }
        }
    }
    if lazy.is_empty() && client_only.is_empty() {
        return LazySites::default();
    }
    let mut collector = Collector {
        scoping,
        lazy: &lazy,
        client_only: &client_only,
        sites: Vec::new(),
    };
    collector.visit_program(program);
    LazySites(collector.sites)
}

struct Collector<'s> {
    scoping: &'s Scoping,
    lazy: &'s FxHashSet<SymbolId>,
    client_only: &'s FxHashSet<SymbolId>,
    sites: Vec<LazySite>,
}

impl<'a> Visit<'a> for Collector<'_> {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let Some(site) = self.site(call) {
            self.sites.push(site);
        }
        walk::walk_call_expression(self, call);
    }
}

impl Collector<'_> {
    fn site(&self, call: &CallExpression<'_>) -> Option<LazySite> {
        let Expression::Identifier(callee) = &call.callee else {
            return None;
        };
        let lazy_module = callee.name.as_str() == "lazyModule";
        let imports = match callee.name.as_str() {
            "lazy" | "lazyModule" => self.lazy,
            "clientOnly" => self.client_only,
            _ => return None,
        };
        let symbol = self
            .scoping
            .get_reference(callee.reference_id())
            .symbol_id()?;
        if !imports.contains(&symbol) {
            return None;
        }
        let arguments = call.arguments.len();
        if lazy_module {
            if arguments != 1 {
                return None;
            }
        } else if arguments == 0 || arguments > 2 {
            return None;
        }
        // A spread in the options slot hides the real arity.
        if !lazy_module && arguments == 2 && call.arguments[1].as_expression().is_none() {
            return None;
        }
        let specifier = import_specifier(call.arguments[0].as_expression()?)?;
        Some(LazySite {
            call: call.node_id(),
            specifier: specifier.to_owned(),
            pad_options: !lazy_module && arguments == 1,
        })
    }
}

/// `() => import("x")`, `() => { return import("x"); }` and the `function` forms: `"x"`.
fn import_specifier<'e>(function: &'e Expression<'_>) -> Option<&'e str> {
    let body = match function {
        Expression::ArrowFunctionExpression(arrow) => match &arrow.body {
            ArrowFunctionBody::FunctionBody(body) => body,
            body => return import_source(body.as_expression()?),
        },
        Expression::FunctionExpression(function) => function.body.as_ref()?,
        _ => return None,
    };
    match body.statements.as_slice() {
        [Statement::ReturnStatement(statement)] => import_source(statement.argument.as_ref()?),
        _ => None,
    }
}

/// The literal of `import("x")`; `None` with import options or an import phase.
fn import_source<'e>(expression: &'e Expression<'_>) -> Option<&'e str> {
    let Expression::ImportExpression(import) = expression else {
        return None;
    };
    if import.options.is_some() || import.phase.is_some() {
        return None;
    }
    let Expression::StringLiteral(source) = &import.source else {
        return None;
    };
    source.value.as_str()
}
