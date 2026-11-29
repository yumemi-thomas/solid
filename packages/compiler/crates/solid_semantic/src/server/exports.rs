//! A module-level directive: every export is a server function. The pass registers each
//! export's evaluated value (the terminal initializer its binding traces to) and the client
//! build is rebuilt from those exports alone, so an export it cannot trace is an error.
//!
//! The pass bubbles the top-level function declarations first (`const f = function f() {}`
//! hoisted, `export { f }` or `export default f` left in place, and a generated binding for an
//! anonymous default export), then traces. This walks the original statements in that order.

use oxc_ast::ast::*;
use oxc_span::{GetSpan, Span};
use oxc_syntax::node::NodeId;
use rustc_hash::{FxHashMap, FxHashSet};

use super::bubbled;

pub struct ModuleExports {
    /// Each traced binding once, in the order the exports reach it.
    pub bindings: Vec<ExportedBinding>,
    /// `(exported name, index into bindings)`, in export order.
    pub exported: Vec<(String, usize)>,
    /// `export default <anonymous value>` gets a generated binding (`defaultExport_1`).
    pub synthesizes_default: bool,
}

pub struct ExportedBinding {
    pub binding: Binding,
    /// The function's name in its id. `None` names it after the generated default binding.
    pub name: Option<String>,
    /// How many bindings before this one share its name; non-zero values suffix the id.
    pub ordinal: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// A top-level declarator.
    Variable(NodeId),
    /// A top-level function declaration (by its `Function`), bubbled to a `const`.
    Function(NodeId),
    /// The binding generated for an anonymous default export.
    DefaultExport,
}

/// An export a module-level directive cannot register.
pub struct UnsupportedExport {
    pub span: Span,
    pub name: String,
    pub reason: UnsupportedReason,
}

pub enum UnsupportedReason {
    ReExport {
        source: String,
    },
    /// A runtime declaration that is not a registrable binding; `kind` carries its article.
    Declaration {
        kind: &'static str,
    },
    NoInitializer,
    DestructuringPattern,
    NotABinding,
}

/// A top-level statement as bubbling leaves it.
enum Top<'s, 'a> {
    Hoisted(&'s Function<'a>),
    Kept(&'s Statement<'a>),
    /// `export { f }`, left where `export function f() {}` was. It has no span.
    ExportName(&'s str),
    /// `export default f`, left where `export default function f() {}` was.
    ExportDefaultName(&'s str, Span),
    /// `export default defaultExport_1`, after `const defaultExport_1 = <value>`.
    ExportDefaultGenerated,
}

#[derive(Clone, Copy)]
enum Declared<'s, 'a> {
    Variable(&'s VariableDeclarator<'a>),
    Function(&'s Function<'a>),
    DefaultExport(&'s ExportDefaultDeclarationKind<'a>),
}

impl Declared<'_, '_> {
    fn binding(self) -> Binding {
        match self {
            Declared::Variable(declarator) => Binding::Variable(declarator.node_id()),
            Declared::Function(function) => Binding::Function(function.node_id()),
            Declared::DefaultExport(_) => Binding::DefaultExport,
        }
    }

    /// A named function expression names it, otherwise its binding does.
    fn name(self) -> Option<String> {
        let named = |expression: &Expression<'_>| match unwrap_expression(expression) {
            Expression::FunctionExpression(function) => {
                function.id.as_ref().map(|id| id.name.to_string())
            }
            _ => None,
        };
        match self {
            Declared::Variable(declarator) => {
                declarator
                    .init
                    .as_ref()
                    .and_then(named)
                    .or_else(|| match &declarator.id {
                        BindingPattern::BindingIdentifier(id) => Some(id.name.to_string()),
                        _ => Some("anonymous".to_owned()),
                    })
            }
            Declared::Function(function) => function.id.as_ref().map(|id| id.name.to_string()),
            Declared::DefaultExport(value) => value.as_expression().and_then(named),
        }
    }
}

/// Parentheses are gone from the tree; the TS wrappers are what is left to look through.
pub(crate) fn unwrap_expression<'e, 'a>(expression: &'e Expression<'a>) -> &'e Expression<'a> {
    match expression {
        Expression::TSAsExpression(inner) => unwrap_expression(&inner.expression),
        Expression::TSSatisfiesExpression(inner) => unwrap_expression(&inner.expression),
        Expression::TSNonNullExpression(inner) => unwrap_expression(&inner.expression),
        Expression::TSTypeAssertion(inner) => unwrap_expression(&inner.expression),
        Expression::TSInstantiationExpression(inner) => unwrap_expression(&inner.expression),
        other => other,
    }
}

/// Whether bubbling gives this default export a generated binding: an anonymous function
/// declaration, or any value that is not (a TS wrapper around) an identifier.
pub fn synthesizes_default(export: &ExportDefaultDeclaration<'_>) -> bool {
    match &export.declaration {
        ExportDefaultDeclarationKind::FunctionDeclaration(function) => function.id.is_none(),
        declaration => declaration.as_expression().is_some_and(|expression| {
            !matches!(unwrap_expression(expression), Expression::Identifier(_))
        }),
    }
}

fn bubbled_top_level<'s, 'a>(program: &'s Program<'a>) -> Vec<Top<'s, 'a>> {
    let mut top: Vec<Top<'s, 'a>> = program
        .body
        .iter()
        .rev()
        .filter_map(bubbled)
        .map(Top::Hoisted)
        .collect();
    for statement in &program.body {
        let item = match (statement, bubbled(statement)) {
            (Statement::ExportDeclaration(_), Some(function)) => {
                Top::ExportName(function_name(function))
            }
            (Statement::ExportDefaultDeclaration(export), Some(function)) => {
                Top::ExportDefaultName(function_name(function), export.span)
            }
            (_, Some(_)) => continue,
            (Statement::ExportDefaultDeclaration(export), None) if synthesizes_default(export) => {
                Top::ExportDefaultGenerated
            }
            (statement, None) => Top::Kept(statement),
        };
        top.push(item);
    }
    top
}

fn function_name<'s>(function: &'s Function<'_>) -> &'s str {
    function.id.as_ref().map_or("", |id| id.name.as_str())
}

fn variable_declaration<'s, 'a>(
    statement: &'s Statement<'a>,
) -> Option<&'s VariableDeclaration<'a>> {
    match statement {
        Statement::VariableDeclaration(declaration) => Some(declaration),
        Statement::ExportDeclaration(export) => match &export.declaration {
            Declaration::VariableDeclaration(declaration) => Some(declaration),
            _ => None,
        },
        _ => None,
    }
}

struct Tracer<'s, 'a> {
    /// Top-level single-name bindings; a later declaration of a name replaces an earlier one.
    bindings: FxHashMap<&'s str, Declared<'s, 'a>>,
    default_value: Option<&'s ExportDefaultDeclarationKind<'a>>,
    unique: Vec<(Binding, Declared<'s, 'a>)>,
    exported: Vec<(String, usize)>,
}

impl<'s, 'a> Tracer<'s, 'a> {
    /// Follows identifier initializers to the declarator holding the terminal value.
    fn trace(&self, name: &'s str) -> Option<Declared<'s, 'a>> {
        let mut seen = FxHashSet::default();
        let mut current = name;
        loop {
            if !seen.insert(current) {
                return None;
            }
            let declared = *self.bindings.get(current)?;
            if let Declared::Variable(declarator) = declared
                && let Expression::Identifier(identifier) =
                    unwrap_expression(declarator.init.as_ref()?)
            {
                current = identifier.name.as_str();
                continue;
            }
            return Some(declared);
        }
    }

    fn push(&mut self, exported: String, declared: Declared<'s, 'a>) {
        let binding = declared.binding();
        let index = match self.unique.iter().position(|(seen, _)| *seen == binding) {
            Some(index) => index,
            None => {
                self.unique.push((binding, declared));
                self.unique.len() - 1
            }
        };
        self.exported.push((exported, index));
    }

    fn push_traced(&mut self, exported: String, name: &'s str) {
        if let Some(declared) = self.trace(name) {
            self.push(exported, declared);
        }
    }

    fn is_traced(&self, name: &str) -> bool {
        self.exported.iter().any(|(exported, _)| exported == name)
    }
}

pub(crate) fn analyze(program: &Program<'_>) -> (ModuleExports, Option<UnsupportedExport>) {
    let top = bubbled_top_level(program);
    let mut tracer = Tracer {
        bindings: FxHashMap::default(),
        default_value: None,
        unique: Vec::new(),
        exported: Vec::new(),
    };
    for item in &top {
        match item {
            Top::Hoisted(function) => {
                tracer
                    .bindings
                    .insert(function_name(function), Declared::Function(function));
            }
            Top::Kept(statement) => {
                for declarator in variable_declaration(statement)
                    .into_iter()
                    .flat_map(|declaration| &declaration.declarations)
                {
                    if let BindingPattern::BindingIdentifier(id) = &declarator.id {
                        tracer
                            .bindings
                            .insert(id.name.as_str(), Declared::Variable(declarator));
                    }
                }
            }
            _ => {}
        }
    }
    tracer.default_value = program.body.iter().find_map(|statement| match statement {
        Statement::ExportDefaultDeclaration(export) if synthesizes_default(export) => {
            Some(&export.declaration)
        }
        _ => None,
    });

    for item in &top {
        match item {
            Top::Kept(Statement::ExportDefaultDeclaration(export)) => {
                if let Some(expression) = export.declaration.as_expression()
                    && let Expression::Identifier(identifier) = unwrap_expression(expression)
                {
                    tracer.push_traced("default".to_owned(), identifier.name.as_str());
                }
            }
            Top::ExportDefaultName(name, _) => tracer.push_traced("default".to_owned(), name),
            Top::ExportDefaultGenerated => {
                let value = tracer
                    .default_value
                    .expect("a synthesized default has a value");
                tracer.push("default".to_owned(), Declared::DefaultExport(value));
            }
            Top::Kept(Statement::ExportNamedDeclaration(export)) => {
                if export.export_kind == ImportOrExportKind::Type {
                    continue;
                }
                for specifier in &export.specifiers {
                    if let Some(local) = specifier.local.identifier_name() {
                        tracer.push_traced(export_specifier_name(specifier), local.as_str());
                    }
                }
            }
            Top::ExportName(name) => tracer.push_traced((*name).to_owned(), name),
            Top::Kept(Statement::ExportDeclaration(export)) => {
                if let Declaration::VariableDeclaration(declaration) = &export.declaration {
                    for declarator in &declaration.declarations {
                        if let BindingPattern::BindingIdentifier(id) = &declarator.id {
                            tracer.push_traced(id.name.to_string(), id.name.as_str());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let unsupported = check_supported_exports(&top, &tracer);
    let mut seen: FxHashMap<String, u32> = FxHashMap::default();
    let bindings = tracer
        .unique
        .iter()
        .map(|&(binding, declared)| {
            let name = declared.name();
            // The generated default binding's name is unique by construction.
            let ordinal = match &name {
                None => 0,
                Some(name) => match seen.get_mut(name) {
                    Some(count) => {
                        *count += 1;
                        *count
                    }
                    None => {
                        seen.insert(name.clone(), 0);
                        0
                    }
                },
            };
            ExportedBinding {
                binding,
                name,
                ordinal,
            }
        })
        .collect();
    let exports = ModuleExports {
        bindings,
        exported: tracer.exported,
        synthesizes_default: tracer.default_value.is_some(),
    };
    (exports, unsupported)
}

/// The first export the pass cannot register, in bubbled order.
fn check_supported_exports(
    top: &[Top<'_, '_>],
    tracer: &Tracer<'_, '_>,
) -> Option<UnsupportedExport> {
    for item in top {
        let statement = match item {
            Top::Kept(statement) => statement,
            Top::ExportName(name) => {
                if !tracer.is_traced(name) {
                    return Some(UnsupportedExport {
                        span: Span::default(),
                        name: (*name).to_owned(),
                        reason: UnsupportedReason::NotABinding,
                    });
                }
                continue;
            }
            Top::ExportDefaultName(_, span) => {
                if !tracer.is_traced("default") {
                    return Some(UnsupportedExport {
                        span: *span,
                        name: "default".to_owned(),
                        reason: UnsupportedReason::NotABinding,
                    });
                }
                continue;
            }
            Top::Hoisted(_) | Top::ExportDefaultGenerated => continue,
        };
        match statement {
            Statement::ExportAllDeclaration(export) => {
                if export.export_kind == ImportOrExportKind::Type {
                    continue;
                }
                let name = export
                    .exported
                    .as_ref()
                    .and_then(|exported| exported.identifier_name())
                    .map_or_else(|| "*".to_owned(), |name| name.to_string());
                return Some(UnsupportedExport {
                    span: export.span,
                    name,
                    reason: UnsupportedReason::ReExport {
                        source: export.source.value.display().to_string(),
                    },
                });
            }
            Statement::ExportFromDeclaration(export) => {
                if export.export_kind == ImportOrExportKind::Type {
                    continue;
                }
                if let Some(specifier) = export
                    .specifiers
                    .iter()
                    .find(|specifier| specifier.export_kind != ImportOrExportKind::Type)
                {
                    return Some(UnsupportedExport {
                        span: specifier.span,
                        name: export_specifier_name(specifier),
                        reason: UnsupportedReason::ReExport {
                            source: export.source.value.display().to_string(),
                        },
                    });
                }
            }
            Statement::ExportNamedDeclaration(export) => {
                if export.export_kind == ImportOrExportKind::Type {
                    continue;
                }
                for specifier in &export.specifiers {
                    if specifier.export_kind == ImportOrExportKind::Type {
                        continue;
                    }
                    let name = export_specifier_name(specifier);
                    if !tracer.is_traced(&name) {
                        return Some(UnsupportedExport {
                            span: specifier.span,
                            name,
                            reason: UnsupportedReason::NotABinding,
                        });
                    }
                }
            }
            Statement::ExportDeclaration(export) => {
                if let Some(unsupported) = check_exported_declaration(&export.declaration, tracer) {
                    return Some(unsupported);
                }
            }
            Statement::ExportDefaultDeclaration(export) => {
                if tracer.is_traced("default") {
                    continue;
                }
                let reason = match &export.declaration {
                    ExportDefaultDeclarationKind::ClassDeclaration(_) => {
                        UnsupportedReason::Declaration { kind: "a class" }
                    }
                    // Every other default form got a binding from bubbling, so what is left
                    // untraced is a TS declaration with no runtime value.
                    _ => UnsupportedReason::NotABinding,
                };
                return Some(UnsupportedExport {
                    span: export.span,
                    name: "default".to_owned(),
                    reason,
                });
            }
            _ => {}
        }
    }
    None
}

fn check_exported_declaration(
    declaration: &Declaration<'_>,
    tracer: &Tracer<'_, '_>,
) -> Option<UnsupportedExport> {
    match declaration {
        Declaration::VariableDeclaration(variable) => {
            // `export declare const x: number` is ambient and erased.
            if variable.declare {
                return None;
            }
            for declarator in &variable.declarations {
                let BindingPattern::BindingIdentifier(id) = &declarator.id else {
                    return Some(UnsupportedExport {
                        span: declarator.span,
                        name: "this export".to_owned(),
                        reason: UnsupportedReason::DestructuringPattern,
                    });
                };
                let reason = if declarator.init.is_none() {
                    UnsupportedReason::NoInitializer
                } else if !tracer.is_traced(&id.name) {
                    UnsupportedReason::NotABinding
                } else {
                    continue;
                };
                return Some(UnsupportedExport {
                    span: declarator.span,
                    name: id.name.to_string(),
                    reason,
                });
            }
            None
        }
        Declaration::ClassDeclaration(class) => (!class.declare).then(|| UnsupportedExport {
            span: class.span,
            name: class
                .id
                .as_ref()
                .map_or_else(|| "this class".to_owned(), |id| id.name.to_string()),
            reason: UnsupportedReason::Declaration { kind: "a class" },
        }),
        Declaration::TSEnumDeclaration(declared) => Some(UnsupportedExport {
            span: declared.span,
            name: declared.id.name.to_string(),
            reason: UnsupportedReason::Declaration { kind: "an enum" },
        }),
        Declaration::TSNamespaceDeclaration(declared) => Some(UnsupportedExport {
            span: declared.span,
            name: declared.id.name.to_string(),
            reason: UnsupportedReason::Declaration {
                kind: "a namespace",
            },
        }),
        Declaration::TSExternalModuleDeclaration(_) | Declaration::TSImportEqualsDeclaration(_) => {
            Some(UnsupportedExport {
                span: declaration.span(),
                name: "this export".to_owned(),
                reason: UnsupportedReason::NotABinding,
            })
        }
        // Function declarations are bubbled away; `type` and `interface` are erased.
        _ => None,
    }
}

fn export_specifier_name(specifier: &ExportSpecifier<'_>) -> String {
    match &specifier.exported {
        ModuleExportName::StringLiteral(literal) => literal.value.display().to_string(),
        other => other
            .identifier_name()
            .map(|name| name.to_string())
            .unwrap_or_default(),
    }
}
