//! Where each `this` capture goes (Babel's `transformThis`), decided on the source alone.
//!
//! A root that replaces its own `this` ([`Plans::this_capturers`]) writes `const _self$ = this;`
//! once for a run of capturing roots. Walking the module in source order: the first capturing
//! root makes a capture, and the capturing roots met after it join it until it is placed. It is
//! placed when the walk leaves the source function or arrow it was made in (at the top of that
//! function), after the statement of a class method it was made in (before that statement), at
//! once around a root with no function around it, and at once in the body of the class
//! property arrow whose expression body is the root.
//!
//! A function's parameters do not see its body, so a root in them never joins a capture at the
//! top of that body. In an arrow's parameters `this` is the `this` around the arrow: the root
//! belongs to the frame outside. In a function's own parameters `this` is the function's, which
//! nothing outside reaches: the root captures around its value.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_syntax::node::NodeId;
use oxc_syntax::scope::ScopeFlags;

use crate::{Plans, RootKey, RootSite};

/// One `const _self$ = this;`: the roots that write it, in source order, and where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturePlan {
    pub roots: Vec<RootKey>,
    pub site: CaptureSite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureSite {
    /// At the top of this source function or arrow (an expression body becomes a block).
    FunctionTop(NodeId),
    /// Before this source statement (and the setup hoisted before it), in a class method.
    BeforeStatement(NodeId),
    /// Around this root's value: `(() => { const _self$ = this; return value; })()`.
    Wrap(RootKey),
    /// The root is the expression body of this class property arrow: the DOM writes the capture
    /// at the top of the arrow's body before the root's value; SSR and universal output at the
    /// top of the arrow.
    ClassArrowBody { arrow: NodeId, root: RootKey },
}

/// The captures of `program`'s roots, in the order they are made.
pub(crate) fn captures(program: &Program<'_>, plans: &Plans) -> Vec<CapturePlan> {
    if plans.this_capturers.is_empty() {
        return Vec::new();
    }
    let mut walk = Walk {
        plans,
        frames: Vec::new(),
        pending: None,
        captures: Vec::new(),
        class_method: false,
        class_arrow: None,
    };
    walk.visit_program(program);
    walk.captures
        .into_iter()
        .filter_map(|(roots, site)| Some(CapturePlan { roots, site: site? }))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    ClassMethod,
    Function,
    /// A non-arrow function's parameters.
    Parameters,
}

struct Walk<'p> {
    plans: &'p Plans,
    frames: Vec<Frame>,
    /// The capture made and not placed yet (an index into `captures`).
    pending: Option<usize>,
    captures: Vec<(Vec<RootKey>, Option<CaptureSite>)>,
    /// The next function is a class method's.
    class_method: bool,
    /// The class property arrow whose expression body is being walked.
    class_arrow: Option<NodeId>,
}

impl Walk<'_> {
    fn place(&mut self, site: CaptureSite) {
        if let Some(index) = self.pending.take() {
            self.captures[index].1 = Some(site);
        }
    }

    /// Walks a source function or arrow. A capture made inside goes at its top. An arrow's
    /// roots join a capture made before it (they read the same `this`); a function's never do.
    fn function(&mut self, frame: Frame, node: NodeId, arrow: bool, walk: impl FnOnce(&mut Self)) {
        self.frames.push(frame);
        let outer = if arrow { None } else { self.pending.take() };
        let entry = self.pending;
        walk(self);
        self.frames.pop();
        if self.pending != entry {
            self.place(CaptureSite::FunctionTop(node));
        }
        if outer.is_some() {
            self.pending = outer;
        }
    }

    fn root(&mut self, node: NodeId) {
        let key = RootKey::Jsx(node);
        if !self.plans.this_capturers.contains(&key) {
            return;
        }
        let index = *self.pending.get_or_insert_with(|| {
            self.captures.push((Vec::new(), None));
            self.captures.len() - 1
        });
        self.captures[index].0.push(key);
        let root = self.plans.root(key);
        match (root.site, self.class_arrow) {
            (RootSite::ArrowClassField { .. }, Some(arrow)) if root.parent.is_none() => {
                self.place(CaptureSite::ClassArrowBody { arrow, root: key });
            }
            _ if matches!(self.frames.last(), None | Some(Frame::Parameters)) => {
                self.place(CaptureSite::Wrap(key));
            }
            _ => {}
        }
    }
}

impl<'a> Visit<'a> for Walk<'_> {
    fn visit_statements(&mut self, statements: &oxc_allocator::Vec<'a, Statement<'a>>) {
        for statement in statements {
            self.visit_statement(statement);
            if self.frames.last() == Some(&Frame::ClassMethod) {
                self.place(CaptureSite::BeforeStatement(statement.node_id()));
            }
        }
    }

    fn visit_function(&mut self, function: &Function<'a>, _: ScopeFlags) {
        let frame = if std::mem::take(&mut self.class_method) {
            Frame::ClassMethod
        } else {
            Frame::Function
        };
        self.frames.push(Frame::Parameters);
        self.visit_formal_parameters(&function.params);
        self.frames.pop();
        self.function(frame, function.node_id(), false, |walk| {
            if let Some(body) = &function.body {
                walk.visit_function_body(body);
            }
        });
    }

    fn visit_method_definition(&mut self, method: &MethodDefinition<'a>) {
        if !matches!(method.key, PropertyKey::PrivateIdentifier(_)) {
            self.class_method = true;
        }
        walk::walk_method_definition(self, method);
        self.class_method = false;
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        let class_arrow = self.class_arrow.take();
        self.visit_formal_parameters(&arrow.params);
        self.function(Frame::Function, arrow.node_id(), true, |walk| {
            walk.class_arrow = class_arrow;
            walk.visit_arrow_function_body(&arrow.body);
            walk.class_arrow = None;
        });
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        if let Some(Expression::ArrowFunctionExpression(arrow)) = &property.value
            && matches!(arrow.get_expression(), Some(Expression::JSXElement(_)))
        {
            self.class_arrow = Some(arrow.node_id());
        }
        walk::walk_property_definition(self, property);
        self.class_arrow = None;
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        self.root(element.node_id());
        walk::walk_jsx_element(self, element);
    }

    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        self.root(fragment.node_id());
        walk::walk_jsx_fragment(self, fragment);
    }
}
