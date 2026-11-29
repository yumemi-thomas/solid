//! `"use server"` functions: which functions the server-function pass extracts, what each one
//! is called, which exports a module-level directive registers, and what makes the file invalid.
//!
//! The pass first bubbles function declarations into `const f = function f() {}` at the top of
//! their statement list, and only then looks for directives. The order it meets functions in
//! (which numbers same-named ids) and the names it gives them are therefore those of the bubbled
//! tree. The visitors here walk the original tree in that order: in each statement list, the
//! named function declarations last to first, then everything else ([`bubbled_order`]).

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_syntax::{node::NodeId, scope::ScopeFlags};
use rustc_hash::{FxHashMap, FxHashSet};
use solid_syntax::Module;

mod broadcast;
mod captures;
mod exports;

pub use broadcast::BroadcastError;
pub use captures::{CaptureError, Implicit};
pub use exports::{
    Binding, ExportedBinding, ModuleExports, UnsupportedExport, UnsupportedReason,
    synthesizes_default,
};

pub struct ServerOptions<'o> {
    /// The directive text, `use server` by default.
    pub directive: &'o str,
    /// Client builds replace extracted functions, which can orphan what only they used.
    pub client: bool,
    /// The modules whose `broadcast`, `respond` and `getRequestEvent` are the runtime's.
    pub runtime_sources: &'o [&'o str],
}

impl Default for ServerOptions<'_> {
    fn default() -> Self {
        Self {
            directive: "use server",
            client: false,
            runtime_sources: &[],
        }
    }
}

pub struct ServerFacts {
    /// `Some` when the module starts with the directive: then its exports are the server
    /// functions, and there are no function-level sites.
    pub module: Option<ModuleExports>,
    /// Functions whose body starts with the directive, in the order the pass extracts them.
    pub sites: Vec<Site>,
    /// The file's names shaped like generated ones (`name_1`), which generated names skip.
    pub taken: FxHashSet<String>,
    /// Why the file cannot be transformed: the first failed check, in the order they run.
    pub error: Option<ServerError>,
}

/// A function the pass replaces with a reference.
pub struct Site {
    /// The `ArrowFunctionExpression` or `Function` node.
    pub function: NodeId,
    /// The dotted path of enclosing names (`handlers.save`), or `anonymous`.
    pub name: String,
    /// How many functions before this one share its name; non-zero values suffix the id.
    pub ordinal: u32,
}

pub enum ServerError {
    Capture(CaptureError),
    Broadcast(BroadcastError),
    Export(UnsupportedExport),
}

impl ServerFacts {
    /// Whether the client build replaces function bodies, the only change that orphans code.
    pub fn replaces_on_client(&self, options: &ServerOptions<'_>) -> bool {
        options.client && self.module.is_none() && !self.sites.is_empty()
    }
}

fn is_module_level(program: &Program<'_>, directive: &str) -> bool {
    program
        .directives
        .iter()
        .any(|entry| entry.expression.value == directive)
}

/// Whether analysis reads scopes for this file: the capture check (the directive appears in the
/// source), the broadcast check (`broadcast` is imported from the runtime), or client
/// dead-code removal (a function body has the directive, written with escapes or not).
pub(crate) fn reads_scopes(module: &Module<'_>, options: &ServerOptions<'_>) -> bool {
    let program = &module.program;
    if broadcast::applies(program, module.source(), options.runtime_sources) {
        return true;
    }
    if is_module_level(program, options.directive) {
        return false;
    }
    if module.source().contains(options.directive) {
        return true;
    }
    options.client && has_marked_function(program, options.directive)
}

fn has_marked_function(program: &Program<'_>, directive: &str) -> bool {
    struct Finder<'d> {
        directive: &'d str,
        found: bool,
    }
    impl<'a> Visit<'a> for Finder<'_> {
        fn visit_function_body(&mut self, body: &FunctionBody<'a>) {
            if body
                .directives
                .iter()
                .any(|entry| entry.expression.value == self.directive)
            {
                self.found = true;
            }
            if !self.found {
                walk::walk_function_body(self, body);
            }
        }
    }
    let mut finder = Finder {
        directive,
        found: false,
    };
    finder.visit_program(program);
    finder.found
}

pub(crate) fn analyze(
    module: &Module<'_>,
    scoping: &Scoping,
    options: &ServerOptions<'_>,
) -> ServerFacts {
    let program = &module.program;
    let source = module.source();
    let broadcast = || {
        broadcast::validate(program, source, scoping, options.runtime_sources)
            .map(ServerError::Broadcast)
    };
    let (module_exports, sites, error) = if is_module_level(program, options.directive) {
        let (exports, unsupported) = exports::analyze(program);
        let error = broadcast().or(unsupported.map(ServerError::Export));
        (Some(exports), Vec::new(), error)
    } else {
        // The capture check's gate is the directive's literal text, as it has always been.
        let capture = source
            .contains(options.directive)
            .then(|| captures::validate(program, scoping, options.directive))
            .flatten()
            .map(ServerError::Capture);
        let error = capture.or_else(broadcast);
        let mut finder = Sites {
            directive: options.directive,
            path: Vec::new(),
            sites: Vec::new(),
            seen: FxHashMap::default(),
        };
        finder.visit_program(program);
        (None, finder.sites, error)
    };
    let generates = module_exports.is_some() || !sites.is_empty();
    ServerFacts {
        module: module_exports,
        sites,
        taken: if generates {
            generated_shaped_names(program)
        } else {
            FxHashSet::default()
        },
        error,
    }
}

/// The function a statement list's bubbling hoists: a named function declaration, exported or not.
pub fn bubbled<'s, 'a>(statement: &'s Statement<'a>) -> Option<&'s Function<'a>> {
    let function = match statement {
        Statement::FunctionDeclaration(function) => function,
        Statement::ExportDeclaration(export) => match &export.declaration {
            Declaration::FunctionDeclaration(function) => function,
            _ => return None,
        },
        Statement::ExportDefaultDeclaration(export) => match &export.declaration {
            ExportDefaultDeclarationKind::FunctionDeclaration(function) => function,
            _ => return None,
        },
        _ => return None,
    };
    function.id.is_some().then_some(&**function)
}

pub enum Bubbled<'s, 'a> {
    /// `const f = function f() {}`, hoisted from a function declaration.
    Hoisted(&'s Function<'a>),
    /// Any other statement, where it was.
    Kept(&'s Statement<'a>),
}

/// A statement list in its bubbled order: the hoisted functions last to first, then the rest.
/// What bubbling leaves in a hoisted export's place (`export { f }`, `export default f`) holds
/// nothing to visit, so it is not listed.
pub fn bubbled_order<'s, 'a>(
    statements: &'s [Statement<'a>],
) -> impl Iterator<Item = Bubbled<'s, 'a>> {
    let hoisted = statements
        .iter()
        .rev()
        .filter_map(bubbled)
        .map(Bubbled::Hoisted);
    let kept = statements
        .iter()
        .filter(|statement| bubbled(statement).is_none())
        .map(Bubbled::Kept);
    hoisted.chain(kept)
}

/// Every binding, reference and label name that has the shape `prefix_<n>` a generated name
/// takes, which are the only ones a generated name can collide with.
fn generated_shaped_names(program: &Program<'_>) -> FxHashSet<String> {
    struct Names(FxHashSet<String>);
    impl Names {
        fn add(&mut self, name: &str) {
            let shaped = name.rsplit_once('_').is_some_and(|(_, suffix)| {
                !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
            });
            if shaped {
                self.0.insert(name.to_owned());
            }
        }
    }
    impl<'a> Visit<'a> for Names {
        fn visit_binding_identifier(&mut self, it: &BindingIdentifier<'a>) {
            self.add(&it.name);
        }
        fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
            self.add(&it.name);
        }
        fn visit_label_identifier(&mut self, it: &LabelIdentifier<'a>) {
            self.add(&it.name);
        }
    }
    let mut names = Names(FxHashSet::default());
    names.visit_program(program);
    names.0
}

/// Path segments must be JS identifiers: the id is `<name>-<hash>[-<ordinal>]`, so a `-` would
/// break `id.split("-")[1]` and a `.` would read as a segment boundary. A key that is not
/// identifier-shaped contributes no segment.
fn identifier_segment(name: &str) -> Option<String> {
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_alphabetic() || first == '_' || first == '$') {
        return None;
    }
    if !chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$') {
        return None;
    }
    Some(name.to_owned())
}

fn static_key_segment(key: &PropertyKey<'_>) -> Option<String> {
    key.static_name()
        .and_then(|name| identifier_segment(name.as_str()?))
}

/// Finds the function-level sites and names each one after its enclosing named containers:
/// declarators, object and class member keys, classes, and named functions.
struct Sites<'d> {
    directive: &'d str,
    path: Vec<String>,
    sites: Vec<Site>,
    seen: FxHashMap<String, u32>,
}

impl Sites<'_> {
    fn has_directive(&self, body: Option<&FunctionBody<'_>>) -> bool {
        body.is_some_and(|body| {
            body.directives
                .iter()
                .any(|entry| entry.expression.value == self.directive)
        })
    }

    fn with_segment(&mut self, segment: Option<String>, walk: impl FnOnce(&mut Self)) {
        let pushed = segment.is_some();
        if let Some(segment) = segment {
            self.path.push(segment);
        }
        walk(self);
        if pushed {
            self.path.pop();
        }
    }

    /// A named function names what is inside it, unless its name repeats the last segment
    /// (`const submit = function submit() {}` is one binding named twice).
    fn own_name_segment(&self, own_name: Option<&str>) -> Option<String> {
        let segment = identifier_segment(own_name?)?;
        (self.path.last() != Some(&segment)).then_some(segment)
    }

    fn record(&mut self, function: NodeId, own_segment: Option<String>) {
        let mut segments: Vec<&str> = self.path.iter().map(String::as_str).collect();
        segments.extend(own_segment.as_deref());
        let name = if segments.is_empty() {
            "anonymous".to_owned()
        } else {
            segments.join(".")
        };
        let ordinal = match self.seen.get_mut(&name) {
            Some(count) => {
                *count += 1;
                *count
            }
            None => {
                self.seen.insert(name.clone(), 0);
                0
            }
        };
        self.sites.push(Site {
            function,
            name,
            ordinal,
        });
    }

    /// `const f = function f() {}`: the declarator names it, and the function's own name
    /// repeats that segment.
    fn visit_hoisted(&mut self, function: &Function<'_>) {
        let name = function.id.as_ref().map(|id| id.name.as_str());
        self.with_segment(name.and_then(identifier_segment), |sites| {
            if sites.has_directive(function.body.as_deref()) {
                let own = sites.own_name_segment(name);
                sites.record(function.node_id(), own);
            } else {
                sites.visit_function(function, ScopeFlags::Function);
            }
        });
    }
}

impl<'a> Visit<'a> for Sites<'_> {
    fn visit_statements(&mut self, statements: &oxc_allocator::Vec<'a, Statement<'a>>) {
        for statement in bubbled_order(statements) {
            match statement {
                Bubbled::Hoisted(function) => self.visit_hoisted(function),
                Bubbled::Kept(statement) => self.visit_statement(statement),
            }
        }
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        let segment = match &declarator.id {
            BindingPattern::BindingIdentifier(id) => identifier_segment(&id.name),
            _ => None,
        };
        self.with_segment(segment, |sites| {
            walk::walk_variable_declarator(sites, declarator);
        });
    }

    /// Reached by functions that are not extracted: their name names what is inside them.
    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        let segment = self.own_name_segment(function.id.as_ref().map(|id| id.name.as_str()));
        self.with_segment(segment, |sites| walk::walk_function(sites, function, flags));
    }

    fn visit_class(&mut self, class: &Class<'a>) {
        let segment = class
            .id
            .as_ref()
            .and_then(|id| identifier_segment(&id.name));
        self.with_segment(segment, |sites| walk::walk_class(sites, class));
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        let segment = static_key_segment(&property.key);
        self.with_segment(segment, |sites| {
            walk::walk_property_definition(sites, property);
        });
    }

    fn visit_method_definition(&mut self, method: &MethodDefinition<'a>) {
        let segment = static_key_segment(&method.key);
        self.with_segment(segment, |sites| walk::walk_method_definition(sites, method));
    }

    fn visit_accessor_property(&mut self, property: &AccessorProperty<'a>) {
        let segment = static_key_segment(&property.key);
        self.with_segment(segment, |sites| {
            walk::walk_accessor_property(sites, property)
        });
    }

    /// Arrows with a block body and function expressions are extracted; nothing inside an
    /// extracted function is.
    fn visit_expression(&mut self, expression: &Expression<'a>) {
        match expression {
            Expression::ArrowFunctionExpression(arrow)
                if !arrow.is_expression() && self.has_directive(arrow.get_function_body()) =>
            {
                self.record(arrow.node_id(), None);
            }
            Expression::FunctionExpression(function)
                if self.has_directive(function.body.as_deref()) =>
            {
                let own = self.own_name_segment(function.id.as_ref().map(|id| id.name.as_str()));
                self.record(function.node_id(), own);
            }
            _ => walk::walk_expression(self, expression),
        }
    }

    /// `{ save() {} }` and accessors are never extracted (Babel's `ObjectMethod`), so a method's
    /// own function is walked past instead of offered to `visit_expression`. A computed key
    /// belongs to the enclosing scope and is walked before the key's segment is pushed.
    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        let segment = static_key_segment(&property.key);
        self.visit_property_key(&property.key);
        let is_method = property.method || property.kind != PropertyKind::Init;
        self.with_segment(segment, |sites| match &property.value {
            Expression::FunctionExpression(function) if is_method => {
                walk::walk_function(sites, function, ScopeFlags::Function);
            }
            value if is_method => walk::walk_expression(sites, value),
            value => sites.visit_expression(value),
        });
    }
}
