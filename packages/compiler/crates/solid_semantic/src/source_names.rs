//! Reactive primitive calls the source-names pass names after the identifier they are declared
//! as: `const [count, setCount] = createSignal(0)` is named `count`.
//!
//! - A call qualifies when its callee resolves to a named import (aliased or not) from one of
//!   [`PRIMITIVE_SOURCES`], or is a member of a namespace import from one (`Solid.createMemo`),
//!   and names a primitive in [`Primitive`].
//! - The name is the declared identifier: a `const`/`let`/`var` binding, the first element of an
//!   array pattern, an object literal's static key, or a class field's. A call in any other
//!   position (TypeScript wrappers looked through) is not named.
//! - Inside a named function that is not a component (first letter not an ASCII capital), the
//!   name is prefixed with the innermost such function's: `createCounter.count`. A function is
//!   named by its own id, or by the declaration, property, method or field it directly
//!   initializes. A class body is not a function.
//! - The options argument decides the edit: a missing one is appended (after `void 0` fillers);
//!   an object literal without a spread is completed; anything else is left alone.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_syntax::{node::NodeId, scope::ScopeFlags, symbol::SymbolId};
use rustc_hash::{FxHashMap, FxHashSet};

/// The modules whose primitives are named. A source that mentions neither has nothing to name.
pub const PRIMITIVE_SOURCES: &[&str] = &["solid-js", "@solidjs/signals"];

pub struct SourceName {
    /// The declared identifier, with the enclosing function's prefix.
    pub name: String,
    /// Where the call starts: the position its `loc` names.
    pub call_start: u32,
    pub options: OptionsSlot,
}

pub enum OptionsSlot {
    /// The call has no options argument: append one, after `pad` `void 0` fillers.
    Missing { call: NodeId, pad: u32 },
    /// An object literal without a spread is in the options slot.
    Literal {
        object: NodeId,
        /// The index of its first `name` property, if it has one.
        name_at: Option<u32>,
        has_loc: bool,
    },
}

#[derive(Default)]
pub struct SourceNames(pub Vec<SourceName>);

/// Where a primitive's options argument sits.
#[derive(Clone, Copy)]
enum Primitive {
    /// `createSignal(value?, options?)`, `createOptimistic`, `createMemo(compute, options?)`.
    OptionsSecond,
    /// `createProjection(fn, seed, options?)`.
    OptionsThird,
    /// `createStore(value, options?)` or `createStore(fn, seed, options?)`, and
    /// `createOptimisticStore`: decided per call by its arguments.
    Store,
}

fn primitive_by_name(name: &str) -> Option<Primitive> {
    match name {
        "createSignal" | "createOptimistic" | "createMemo" => Some(Primitive::OptionsSecond),
        "createProjection" => Some(Primitive::OptionsThird),
        "createStore" | "createOptimisticStore" => Some(Primitive::Store),
        _ => None,
    }
}

pub(crate) fn analyze(program: &Program<'_>, scoping: &Scoping) -> SourceNames {
    let mut named = FxHashMap::default();
    let mut namespaces = FxHashSet::default();
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else {
            continue;
        };
        if !import
            .source
            .value
            .as_str()
            .is_some_and(|source| PRIMITIVE_SOURCES.contains(&source))
        {
            continue;
        }
        for specifier in import.specifiers.iter().flatten() {
            match specifier {
                ImportDeclarationSpecifier::ImportSpecifier(specifier) => {
                    if let Some(primitive) = primitive_by_name(specifier.imported.name().as_str()) {
                        named.insert(specifier.local.symbol_id(), primitive);
                    }
                }
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(specifier) => {
                    namespaces.insert(specifier.local.symbol_id());
                }
                ImportDeclarationSpecifier::ImportDefaultSpecifier(_) => {}
            }
        }
    }
    if named.is_empty() && namespaces.is_empty() {
        return SourceNames::default();
    }
    let mut collector = Collector {
        scoping,
        named: &named,
        namespaces: &namespaces,
        functions: Vec::new(),
        pending_function_name: None,
        sites: Vec::new(),
    };
    collector.visit_program(program);
    SourceNames(collector.sites)
}

struct Collector<'a, 's> {
    scoping: &'s Scoping,
    named: &'s FxHashMap<SymbolId, Primitive>,
    namespaces: &'s FxHashSet<SymbolId>,
    /// Enclosing functions, innermost last; `None` for an unnamed one.
    functions: Vec<Option<&'a str>>,
    /// The name for the function that directly initializes a declaration, property, method or
    /// field; taken by the next function visited.
    pending_function_name: Option<&'a str>,
    sites: Vec<SourceName>,
}

impl<'a> Collector<'a, '_> {
    fn resolve(&self, expression: &Expression<'_>) -> Option<SymbolId> {
        let Expression::Identifier(identifier) = expression else {
            return None;
        };
        self.scoping
            .get_reference(identifier.reference_id())
            .symbol_id()
    }

    fn primitive(&self, callee: &Expression<'_>) -> Option<Primitive> {
        match callee {
            Expression::Identifier(_) => self.named.get(&self.resolve(callee)?).copied(),
            Expression::StaticMemberExpression(member) => {
                let namespace = self.resolve(&member.object)?;
                self.namespaces
                    .contains(&namespace)
                    .then(|| primitive_by_name(member.property.name.as_str()))
                    .flatten()
            }
            _ => None,
        }
    }

    /// The innermost named function's name, unless it is a component.
    fn prefix(&self) -> Option<&'a str> {
        let name = self.functions.iter().rev().flatten().next()?;
        (!is_component_name(name)).then_some(*name)
    }

    /// Records `initializer` when it is a primitive call that can be named `declared`.
    fn consider(&mut self, initializer: &Expression<'_>, declared: Option<&str>) {
        let Some(declared) = declared else {
            return;
        };
        let Expression::CallExpression(call) = unwrap_ts(initializer) else {
            return;
        };
        let Some(primitive) = self.primitive(&call.callee) else {
            return;
        };
        let Some(options) = options_slot(primitive, call) else {
            return;
        };
        let name = match self.prefix() {
            Some(prefix) => format!("{prefix}.{declared}"),
            None => declared.to_owned(),
        };
        self.sites.push(SourceName {
            name,
            call_start: call.span.start,
            options,
        });
    }

    /// Visits an initializer, naming it after the declaration when it is a function.
    fn visit_initializer(&mut self, name: Option<&'a str>, initializer: &Expression<'a>) {
        self.pending_function_name =
            name.filter(|_| is_function_expression(unwrap_ts(initializer)));
        self.visit_expression(initializer);
        self.pending_function_name = None;
    }

    fn in_function(&mut self, name: Option<&'a str>, walk: impl FnOnce(&mut Self)) {
        self.functions.push(name);
        walk(self);
        self.functions.pop();
    }
}

impl<'a> Visit<'a> for Collector<'a, '_> {
    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        walk::walk_binding_pattern(self, &declarator.id);
        let Some(init) = &declarator.init else {
            return;
        };
        let name = declared_name(&declarator.id);
        self.consider(init, name);
        self.visit_initializer(name, init);
    }

    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        walk::walk_property_key(self, &property.key);
        let name = static_key_name(&property.key);
        if property.kind == PropertyKind::Init && !property.method {
            self.consider(&property.value, name);
        }
        self.visit_initializer(name, &property.value);
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        walk::walk_property_key(self, &property.key);
        let Some(value) = &property.value else {
            return;
        };
        let name = static_key_name(&property.key);
        self.consider(value, name);
        self.visit_initializer(name, value);
    }

    fn visit_method_definition(&mut self, method: &MethodDefinition<'a>) {
        walk::walk_property_key(self, &method.key);
        self.pending_function_name = static_key_name(&method.key);
        self.visit_function(&method.value, ScopeFlags::Function);
        self.pending_function_name = None;
    }

    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        let pending = self.pending_function_name.take();
        let name = function.id.as_ref().map(|id| id.name.as_str()).or(pending);
        self.in_function(name, |visitor| {
            walk::walk_function(visitor, function, flags);
        });
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        let name = self.pending_function_name.take();
        self.in_function(name, |visitor| {
            walk::walk_arrow_function_expression(visitor, arrow);
        });
    }
}

/// The options slot of `call`, when the call can take a name there.
fn options_slot(primitive: Primitive, call: &CallExpression<'_>) -> Option<OptionsSlot> {
    let index = options_index(primitive, call)?;
    // A spread before the options slot hides the real arity.
    if call.arguments[..index.min(call.arguments.len())]
        .iter()
        .any(|argument| argument.as_expression().is_none())
    {
        return None;
    }
    let Some(argument) = call.arguments.get(index) else {
        return Some(OptionsSlot::Missing {
            call: call.node_id(),
            pad: (index - call.arguments.len()) as u32,
        });
    };
    let Some(Expression::ObjectExpression(object)) = argument.as_expression().map(unwrap_ts) else {
        return None;
    };
    let mut name_at = None;
    let mut has_loc = false;
    for (at, property) in object.properties.iter().enumerate() {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            // A spread may bring either key.
            return None;
        };
        match static_key_name(&property.key) {
            Some("name") => {
                name_at.get_or_insert(at as u32);
            }
            Some("loc") => has_loc = true,
            _ => {}
        }
    }
    Some(OptionsSlot::Literal {
        object: object.node_id(),
        name_at,
        has_loc,
    })
}

/// Which argument the options object belongs at, or `None` when the call shape is ambiguous.
fn options_index(primitive: Primitive, call: &CallExpression<'_>) -> Option<usize> {
    match primitive {
        Primitive::OptionsSecond => Some(1),
        Primitive::OptionsThird => Some(2),
        Primitive::Store => {
            let first = unwrap_ts(call.arguments.first()?.as_expression()?);
            if is_function_expression(first) {
                // `createStore(draft => …, seed, options?)`
                return Some(2);
            }
            match call.arguments.len() {
                // `createStore(value)`
                1 => Some(1),
                // `createStore(value, { shallow })`: a literal with option keys only. Anything
                // else could be the seed of `createStore(deriveFn, seed)`, `{}` included.
                2 => {
                    let Some(Expression::ObjectExpression(object)) =
                        call.arguments[1].as_expression().map(unwrap_ts)
                    else {
                        return None;
                    };
                    (!object.properties.is_empty()
                        && object.properties.iter().all(|property| match property {
                            ObjectPropertyKind::ObjectProperty(property) => {
                                matches!(static_key_name(&property.key), Some("name" | "shallow"))
                            }
                            ObjectPropertyKind::SpreadProperty(_) => false,
                        }))
                    .then_some(1)
                }
                // `createStore(deriveFn, seed, options)`: only the derived shape takes three.
                3 => Some(2),
                _ => None,
            }
        }
    }
}

/// The name of a static property key (`count`, `"count"`), if it has one.
fn static_key_name<'a>(key: &PropertyKey<'a>) -> Option<&'a str> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
        PropertyKey::StringLiteral(literal) | PropertyKey::StaticStringLiteral(literal) => {
            literal.value.as_str()
        }
        _ => None,
    }
}

/// The binding itself, or the first element of an array pattern (`[count, setCount]`).
fn declared_name<'a>(pattern: &BindingPattern<'a>) -> Option<&'a str> {
    match pattern {
        BindingPattern::BindingIdentifier(id) => Some(id.name.as_str()),
        BindingPattern::ArrayPattern(array) => match array.elements.first()? {
            Some(BindingPattern::BindingIdentifier(id)) => Some(id.name.as_str()),
            _ => None,
        },
        _ => None,
    }
}

/// The expression under TypeScript's no-op wrappers and parentheses.
fn unwrap_ts<'b, 'a>(mut expression: &'b Expression<'a>) -> &'b Expression<'a> {
    loop {
        expression = match expression {
            Expression::TSAsExpression(inner) => &inner.expression,
            Expression::TSSatisfiesExpression(inner) => &inner.expression,
            Expression::TSNonNullExpression(inner) => &inner.expression,
            Expression::TSTypeAssertion(inner) => &inner.expression,
            Expression::ParenthesizedExpression(inner) => &inner.expression,
            other => return other,
        };
    }
}

fn is_function_expression(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)
    )
}

/// Components are PascalCase; their owner already names them, so they give no prefix.
fn is_component_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}
