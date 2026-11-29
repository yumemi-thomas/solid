//! Closure captures of function-level server functions.
//!
//! An extracted function runs somewhere else than where it was written: hoisted to module top
//! level on the server, replaced by a network proxy on the client. A variable captured from a
//! scope between the module and the function would read garbage there, so it is an error. A
//! server function may reference its own parameters and locals, module top-level bindings, and
//! globals.
//!
//! `this` and `arguments` are the same problem without a declaration: a marked arrow takes them
//! from where it was written, which extraction leaves behind. A marked `function` binds its own,
//! as does any `function` or class nested inside the server function.
//!
//! A directive on a method, getter or setter is reported too: the transform never extracts
//! those, so the directive would silently do nothing. Eligibility otherwise mirrors the
//! transform, and directives nested inside a server function are ignored as it ignores them.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::Scoping;
use oxc_span::Span;
use oxc_syntax::scope::{ScopeFlags, ScopeId};

pub enum CaptureError {
    /// A named binding from an enclosing scope between the module and the function.
    Binding {
        name: String,
        reference: Span,
        declaration: Span,
        declared_in_function: bool,
    },
    /// `this` or `arguments`, taken from an enclosing function by a marked arrow.
    Implicit { name: Implicit, span: Span },
    /// The directive sits on a method, getter or setter.
    Method { name: String, span: Span },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Implicit {
    This,
    Arguments,
}

/// The first invalid capture in `program`.
pub(crate) fn validate(
    program: &Program<'_>,
    scoping: &Scoping,
    directive: &str,
) -> Option<CaptureError> {
    let mut validator = Validator {
        scoping,
        directive,
        server_scope: None,
        binds_own_this: false,
        error: None,
    };
    validator.visit_program(program);
    validator.error
}

struct Validator<'s> {
    scoping: &'s Scoping,
    directive: &'s str,
    /// The scope of the server function being validated; the outermost one wins.
    server_scope: Option<ScopeId>,
    /// Whether `this` and `arguments` here are bound by a `function` or class inside the
    /// server function, rather than taken from outside it.
    binds_own_this: bool,
    error: Option<CaptureError>,
}

impl Validator<'_> {
    fn has_directive(&self, body: Option<&FunctionBody<'_>>) -> bool {
        body.is_some_and(|body| {
            body.directives
                .iter()
                .any(|entry| entry.expression.value == self.directive)
        })
    }

    fn enter_server_scope(
        &mut self,
        scope: Option<ScopeId>,
        binds_own_this: bool,
        walk: impl FnOnce(&mut Self),
    ) {
        if self.server_scope.is_some() || scope.is_none() {
            walk(self);
            return;
        }
        self.server_scope = scope;
        self.binds_own_this = binds_own_this;
        walk(self);
        self.server_scope = None;
        self.binds_own_this = false;
    }

    fn with_own_this(&mut self, walk: impl FnOnce(&mut Self)) {
        let previous = std::mem::replace(&mut self.binds_own_this, true);
        walk(self);
        self.binds_own_this = previous;
    }

    fn check_implicit(&mut self, name: Implicit, span: Span) {
        if self.error.is_some() || self.server_scope.is_none() || self.binds_own_this {
            return;
        }
        self.error = Some(CaptureError::Implicit { name, span });
    }

    /// A directive on a method, getter or setter, outside any server function (inside one, the
    /// whole body ships to the server and the directive changes nothing).
    fn check_method_directive(
        &mut self,
        body: Option<&FunctionBody<'_>>,
        key: &PropertyKey<'_>,
        span: Span,
    ) {
        if self.error.is_some() || self.server_scope.is_some() || !self.has_directive(body) {
            return;
        }
        let name = key.static_name().map_or_else(
            || "this method".to_owned(),
            |name| format!("`{}`", name.display()),
        );
        self.error = Some(CaptureError::Method { name, span });
    }

    fn check_reference(&mut self, identifier: &IdentifierReference<'_>) {
        if self.error.is_some() {
            return;
        }
        let Some(server_scope) = self.server_scope else {
            return;
        };
        let Some(reference_id) = identifier.reference_id.get() else {
            return;
        };
        let reference = self.scoping.get_reference(reference_id);
        // Type-only references are erased from the output.
        if !reference.flags().is_value() {
            return;
        }
        let Some(symbol) = reference.symbol_id() else {
            // A global, or the implicit `arguments` of an enclosing function.
            if identifier.name == "arguments" {
                self.check_implicit(Implicit::Arguments, identifier.span);
            }
            return;
        };
        let declared_in = self.scoping.symbol_scope_id(symbol);
        if declared_in == self.scoping.root_scope_id() {
            return;
        }
        if self
            .scoping
            .scope_ancestors(declared_in)
            .any(|scope| scope == server_scope)
        {
            return;
        }
        self.error = Some(CaptureError::Binding {
            name: identifier.name.to_string(),
            reference: identifier.span,
            declaration: self.scoping.symbol_span(symbol),
            declared_in_function: self.scoping.scope_flags(declared_in).is_function(),
        });
    }
}

impl<'a> Visit<'a> for Validator<'_> {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        self.check_reference(it);
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        if self.error.is_some() {
            return;
        }
        // A marked `function` binds its own `this`/`arguments`; a marked arrow does not.
        let marked = match expression {
            Expression::ArrowFunctionExpression(arrow)
                if !arrow.is_expression() && self.has_directive(arrow.get_function_body()) =>
            {
                Some((arrow.scope_id.get(), false))
            }
            Expression::FunctionExpression(function)
                if self.has_directive(function.body.as_deref()) =>
            {
                Some((function.scope_id.get(), true))
            }
            _ => None,
        };
        match marked {
            Some((scope, binds_own_this)) => {
                self.enter_server_scope(scope, binds_own_this, |validator| {
                    walk::walk_expression(validator, expression);
                });
            }
            None => walk::walk_expression(self, expression),
        }
    }

    /// Function declarations are bubbled into function expressions, so a marked one is
    /// extracted; any other `function` binds its own `this` and `arguments`.
    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        if self.error.is_some() {
            return;
        }
        if function.is_declaration() && self.has_directive(function.body.as_deref()) {
            self.enter_server_scope(function.scope_id.get(), true, |validator| {
                walk::walk_function(validator, function, flags);
            });
            return;
        }
        self.with_own_this(|validator| walk::walk_function(validator, function, flags));
    }

    fn visit_class(&mut self, class: &Class<'a>) {
        self.with_own_this(|validator| walk::walk_class(validator, class));
    }

    fn visit_this_expression(&mut self, this: &ThisExpression) {
        self.check_implicit(Implicit::This, this.span);
    }

    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        if !(property.method || property.kind != PropertyKind::Init) {
            walk::walk_object_property(self, property);
            return;
        }
        if let Expression::FunctionExpression(function) = &property.value {
            self.check_method_directive(function.body.as_deref(), &property.key, property.span);
        }
        if self.error.is_some() {
            return;
        }
        self.visit_property_key(&property.key);
        match &property.value {
            Expression::FunctionExpression(function) => {
                self.with_own_this(|validator| {
                    walk::walk_function(validator, function, ScopeFlags::Function);
                });
            }
            other => self.visit_expression(other),
        }
    }

    fn visit_method_definition(&mut self, method: &MethodDefinition<'a>) {
        self.check_method_directive(method.value.body.as_deref(), &method.key, method.span);
        if self.error.is_none() {
            walk::walk_method_definition(self, method);
        }
    }
}
