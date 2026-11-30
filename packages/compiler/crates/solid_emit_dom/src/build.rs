//! Builds the nodes of a laid-out root.
//!
//! Hole expressions move out of the root's JSX (the root is replaced, so nothing else reads
//! them); every generated node carries the span legacy gives it, which places comments and
//! source-map segments.

use oxc_allocator::{Box as ArenaBox, CloneIn, GetAllocator, TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::VisitMut;
use oxc_span::{SPAN, Span};
use oxc_str::{Ident, Str};
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
use solid_kernel::Imports;
use solid_plan::Condition;

use crate::attrs::numbered_id;
use crate::build_component::{build_component, build_fragment};
use crate::{
    AttrValue, Declaration, DeclarationInit, EffectCall, EventCall, EventForm, HoleValue,
    InsertCall, Label, Layout, Marker, NodeInsert, NodeLayout, Operation, RefCall, RootLayout,
    Shape, Walk, WriteShape,
};
use solid_plan::{Confident, ExprRef, RefKind};

/// Lowers the roots nested in the expressions a root moves into its output (the `jsx` pass).
pub trait Nested<'a> {
    /// Replaces each root inside `expression` with its output.
    fn splice(&mut self, expression: &mut Expression<'a>);
    /// Replaces each root inside the statements, hoisting the setup of a `var` initializer or
    /// `return` root before its statement.
    fn splice_statements(&mut self, statements: &mut ArenaVec<'a, Statement<'a>>);
    /// Builds the root `root` is (a JSX element or fragment), its setup apart.
    fn build(&mut self, root: Expression<'a>) -> Built<'a>;
    /// A root no source node holds (a lowered `<Show>`'s consequent) was built from these
    /// expressions.
    fn built_in_place(&mut self) {}
}

/// A root's container expressions, moved out of its JSX, by node; each one's nested roots are
/// lowered as it is taken.
pub struct Sources<'a, 'n> {
    allocator: &'a oxc_allocator::Allocator,
    expressions: FxHashMap<NodeId, Expression<'a>>,
    /// Object attribute values whose property values were split out into `expressions`, by
    /// the attribute's expression, with the node of each value they held.
    shells: FxHashMap<NodeId, (Expression<'a>, Vec<NodeId>)>,
    nested: &'n mut dyn Nested<'a>,
    /// The JSX nodes of the roots nested in the root's expressions (`Root::jsx`).
    nested_roots: Vec<NodeId>,
    /// Which nodes hold which roots.
    extents: &'n solid_semantic::Extents,
    /// Every root's layout, for the roots built from this root's own expressions (a lowered
    /// `<Show>`'s consequent).
    roots: &'n FxHashMap<solid_plan::RootKey, NodeLayout<'n>>,
    /// The `_self$` each captured `this` is written as.
    pub(crate) this_names: &'n FxHashMap<NodeId, String>,
    /// While a `<Show>` callback's body is built: a copy of `when`, the `u()` calls each
    /// expression taken has replaced by one, and the bare reads by an arrow returning one.
    substitution: Option<(Expression<'a>, Vec<NodeId>, Vec<NodeId>)>,
}

impl<'a, 'n> Sources<'a, 'n> {
    /// Moves every expression of `root`'s containers, spread children and spread attributes out
    /// of its JSX (an element or a fragment).
    pub fn new(
        root: &mut Expression<'a>,
        ast: &AstBuilder<'a>,
        nested: &'n mut dyn Nested<'a>,
        nested_roots: Vec<NodeId>,
        extents: &'n solid_semantic::Extents,
        layout: &'n Layout<'n>,
    ) -> Self {
        let roots = &layout.roots;
        let this_names = &layout.this_names;
        Self {
            allocator: ast.allocator(),
            expressions: take_sources(root, ast),
            shells: FxHashMap::default(),
            nested,
            nested_roots,
            extents,
            roots,
            this_names,
            substitution: None,
        }
    }

    /// Replaces the planned `u()` calls in `expression` by copies of `when`, and the bare reads
    /// by `() => { return when; }`.
    fn substitute(&self, expression: &mut Expression<'a>) {
        struct Substitute<'s, 'a> {
            allocator: &'a oxc_allocator::Allocator,
            when: &'s Expression<'a>,
            calls: &'s [NodeId],
            bare: &'s [NodeId],
        }
        impl<'a> VisitMut<'a> for Substitute<'_, 'a> {
            fn visit_expression(&mut self, expression: &mut Expression<'a>) {
                if let Expression::CallExpression(call) = expression
                    && self.calls.contains(&call.node_id())
                {
                    // The copy stands where the call was: the plan's references to it hold.
                    let copy = self.when.clone_in(self.allocator);
                    copy.set_node_id(call.node_id());
                    *expression = copy;
                    return;
                }
                if let Expression::Identifier(read) = expression
                    && self.bare.contains(&read.node_id())
                {
                    let ast = AstBuilder::new(self.allocator);
                    let arrow = thunk(&ast, read.span, self.when.clone_in(self.allocator));
                    arrow.set_node_id(read.node_id());
                    *expression = arrow;
                    return;
                }
                oxc_ast_visit::walk_mut::walk_expression(self, expression);
            }
        }
        if let Some((when, calls, bare)) = &self.substitution {
            Substitute {
                allocator: self.allocator,
                when,
                calls,
                bare,
            }
            .visit_expression(expression);
        }
        if !self.this_names.is_empty() {
            self.substitute_this(expression);
        }
    }

    /// Replaces each captured `this` in `expression` by its `_self$` (keeping its node id).
    fn substitute_this(&self, expression: &mut Expression<'a>) {
        struct SubstituteThis<'s, 'a> {
            ast: AstBuilder<'a>,
            names: &'s FxHashMap<NodeId, String>,
        }
        impl<'a> VisitMut<'a> for SubstituteThis<'_, 'a> {
            fn visit_expression(&mut self, expression: &mut Expression<'a>) {
                if let Expression::ThisExpression(this) = expression
                    && let Some(name) = self.names.get(&this.node_id())
                {
                    let node = this.node_id();
                    let replacement = identifier(&self.ast, this.span, name);
                    replacement.set_node_id(node);
                    *expression = replacement;
                    return;
                }
                oxc_ast_visit::walk_mut::walk_expression(self, expression);
            }
        }
        SubstituteThis {
            ast: AstBuilder::new(self.allocator),
            names: self.this_names,
        }
        .visit_expression(expression);
    }

    /// Lowers the roots inside `expression`, if it holds any.
    fn splice(&mut self, expression: &mut Expression<'a>) {
        let node = expression.node_id();
        // An expression that is a root, or one whose range holds a root.
        let last = self.extents.of(node).unwrap_or(node);
        if self
            .nested_roots
            .iter()
            .any(|&nested| node <= nested && nested <= last)
        {
            self.nested.splice(expression);
        }
    }

    /// An expression as moved out of the root, before any substitution.
    fn remove_raw(&mut self, value: ExprRef) -> Expression<'a> {
        self.expressions
            .remove(&value.0)
            .expect("every runtime value was taken from the root")
    }

    fn remove(&mut self, value: ExprRef) -> Expression<'a> {
        let mut expression = self.remove_raw(value);
        self.substitute(&mut expression);
        expression
    }

    /// The expression, its nested roots lowered in place.
    pub(crate) fn take(&mut self, value: ExprRef) -> Expression<'a> {
        let mut expression = self.remove(value);
        self.splice(&mut expression);
        expression
    }

    /// Moves the values of an object attribute (or of a class array's final object) out of it,
    /// each under its own node; the object stays as a shell.
    // Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
    #[allow(clippy::wildcard_enum_match_arm)]
    fn explode(&mut self, container: ExprRef) {
        if self.shells.contains_key(&container.0) {
            return;
        }
        let mut whole = self.remove_raw(container);
        let object = match &mut whole {
            Expression::ObjectExpression(object) => object,
            Expression::ArrayExpression(array) => match array.elements.last_mut() {
                Some(ArrayExpressionElement::ObjectExpression(object)) => object,
                _ => unreachable!("a class array ends in an object"),
            },
            _ => unreachable!("planned as an object"),
        };
        let mut values = Vec::with_capacity(object.properties.len());
        for property in object.properties.iter_mut() {
            let value = match property {
                ObjectPropertyKind::ObjectProperty(property) => &mut property.value,
                ObjectPropertyKind::SpreadProperty(spread) => &mut spread.argument,
            };
            values.push(value.node_id());
            let mut part = value.take_in(&self.allocator);
            self.substitute(&mut part);
            self.expressions.insert(values[values.len() - 1], part);
        }
        self.shells.insert(container.0, (whole, values));
    }

    /// A property value split out of the object attribute `container`.
    pub(crate) fn take_part(&mut self, container: ExprRef, value: ExprRef) -> Expression<'a> {
        if !self.expressions.contains_key(&value.0) {
            self.explode(container);
        }
        self.take(value)
    }

    /// An object attribute with the properties `keep` (all when `None`), the values `folds`
    /// names replaced by their literals.
    pub(crate) fn take_object(
        &mut self,
        source: ExprRef,
        keep: Option<&[u32]>,
        folds: &[(u32, solid_plan::Fold)],
    ) -> Expression<'a> {
        if keep.is_none() && folds.is_empty() && !self.shells.contains_key(&source.0) {
            return self.take(source);
        }
        self.explode(source);
        let (mut whole, values) = self.shells.remove(&source.0).expect("exploded");
        let Expression::ObjectExpression(object) = &mut whole else {
            unreachable!("an object attribute is an object");
        };
        let ast = AstBuilder::new(self.allocator);
        let mut properties = ArenaVec::with_capacity_in(object.properties.len(), &ast);
        for (index, mut property) in object.properties.drain(..).enumerate() {
            let index = index as u32;
            if keep.is_some_and(|keep| !keep.contains(&index)) {
                continue;
            }
            let fold = folds
                .iter()
                .find(|(folded, _)| *folded == index)
                .map(|(_, fold)| fold);
            let slot = match &mut property {
                ObjectPropertyKind::ObjectProperty(property) => &mut property.value,
                ObjectPropertyKind::SpreadProperty(spread) => &mut spread.argument,
            };
            let value = self.take(ExprRef(values[index as usize]));
            *slot = match fold {
                Some(fold) => apply_fold(&ast, value, fold),
                None => value,
            };
            properties.push(property);
        }
        object.properties = properties;
        // Computed keys stayed in the shell.
        if !self.this_names.is_empty() {
            self.substitute_this(&mut whole);
        }
        whole
    }

    /// An expression with its nested roots lowered, a root itself with its setup apart.
    fn returned(&mut self, expression: Expression<'a>) -> (Vec<Statement<'a>>, Expression<'a>) {
        if matches!(
            expression,
            Expression::JSXElement(_) | Expression::JSXFragment(_)
        ) {
            let built = self.nested.build(expression);
            return (built.setup, built.value);
        }
        let mut expression = expression;
        self.splice(&mut expression);
        (Vec::new(), expression)
    }

    /// A bound handler's handler and data, the roots in them lowered (the elements after them are
    /// dropped, and the roots in those never laid out).
    pub(crate) fn take_bound(
        &mut self,
        value: ExprRef,
    ) -> (Expression<'a>, Option<Expression<'a>>) {
        let (mut handler, mut data) = array_parts(self.remove(value));
        self.splice(&mut handler);
        if let Some(data) = &mut data {
            self.splice(data);
        }
        (handler, data)
    }

    /// The span of an expression a folded value replaces, its roots never lowered.
    pub(crate) fn span_of(&mut self, value: ExprRef) -> Span {
        oxc_span::GetSpan::span(&self.remove_raw(value))
    }

    /// Whether `value` is a root lowered to an arrow called in place.
    pub(crate) fn lowered_call(&self, value: ExprRef) -> bool {
        self.roots
            .get(&solid_plan::RootKey::Jsx(value.0))
            .is_some_and(crate::universal::lowered_call)
    }

    /// The expression a generated function returns: a root returned this way is lowered with
    /// its setup in the function's body.
    pub(crate) fn take_returned(&mut self, value: ExprRef) -> (Vec<Statement<'a>>, Expression<'a>) {
        let expression = self.remove(value);
        self.returned(expression)
    }

    /// The statements of a zero-argument arrow called in place (`call`), for a getter's body:
    /// its block, or `return` of its expression.
    // Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
    #[allow(clippy::wildcard_enum_match_arm)]
    pub(crate) fn take_inlined(
        &mut self,
        ast: &AstBuilder<'a>,
        span: Span,
        call: ExprRef,
    ) -> Vec<Statement<'a>> {
        let Expression::CallExpression(called) = self.remove(call) else {
            unreachable!("planned as a call");
        };
        let Expression::ArrowFunctionExpression(arrow) = called.unbox().callee else {
            unreachable!("planned as an arrow call");
        };
        match arrow.unbox().body {
            ArrowFunctionBody::FunctionBody(body) => {
                let mut statements = body.unbox().statements;
                self.nested.splice_statements(&mut statements);
                statements.into_iter().collect()
            }
            body => {
                let (mut setup, value) = self.returned(body.into_expression());
                setup.push(Statement::new_return_statement(span, Some(value), ast));
                setup
            }
        }
    }
}

/// Moves every expression of a root's containers, spread children and spread attributes out of
/// its JSX (an element or a fragment).
fn take_sources<'a>(
    root: &mut Expression<'a>,
    ast: &AstBuilder<'a>,
) -> FxHashMap<NodeId, Expression<'a>> {
    struct Take<'a, 'b> {
        ast: &'b AstBuilder<'a>,
        sources: FxHashMap<NodeId, Expression<'a>>,
    }
    impl<'a> VisitMut<'a> for Take<'a, '_> {
        fn visit_jsx_expression_container(&mut self, container: &mut JSXExpressionContainer<'a>) {
            if let Some(expression) = container.expression.as_expression() {
                let node = expression.node_id();
                let expression = container.expression.take_in(self.ast).into_expression();
                self.sources.insert(node, expression);
            }
        }
        fn visit_jsx_spread_child(&mut self, spread: &mut JSXSpreadChild<'a>) {
            let node = spread.expression.node_id();
            self.sources
                .insert(node, spread.expression.take_in(self.ast));
        }
        fn visit_jsx_spread_attribute(&mut self, spread: &mut JSXSpreadAttribute<'a>) {
            let node = spread.argument.node_id();
            self.sources.insert(node, spread.argument.take_in(self.ast));
        }
    }
    let mut take = Take {
        ast,
        sources: FxHashMap::default(),
    };
    take.visit_expression(root);
    take.sources
}

pub(crate) fn identifier<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Expression<'a> {
    Expression::new_identifier(span, Ident::from_str_in(name, ast), ast)
}

pub(crate) fn call<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: Expression<'a>,
    arguments: ArenaVec<'a, Argument<'a>>,
) -> Expression<'a> {
    Expression::new_call_expression(span, callee, None, arguments, false, ast)
}

pub(crate) fn member<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    object: Expression<'a>,
    name: &str,
) -> Expression<'a> {
    Expression::new_static_member_expression(
        span,
        object,
        IdentifierName::new(span, Ident::from_str_in(name, ast), ast),
        false,
        ast,
    )
}

/// `const name = this;`, every node spanned `span`.
pub fn const_this<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Statement<'a> {
    let declarator = VariableDeclarator::new(
        span,
        BindingPattern::new_binding_identifier(span, Ident::from_str_in(name, ast), ast),
        None,
        Some(Expression::new_this_expression(span, ast)),
        false,
        ast,
    );
    Statement::VariableDeclaration(VariableDeclaration::boxed(
        span,
        VariableDeclarationKind::Const,
        ArenaVec::from_value_in(declarator, ast),
        false,
        ast,
    ))
}

pub(crate) fn var_statement<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    init: Expression<'a>,
) -> Statement<'a> {
    let declarator = VariableDeclarator::new(
        span,
        BindingPattern::new_binding_identifier(span, Ident::from_str_in(name, ast), ast),
        None,
        Some(init),
        false,
        ast,
    );
    Statement::VariableDeclaration(VariableDeclaration::boxed(
        span,
        VariableDeclarationKind::Var,
        ArenaVec::from_value_in(declarator, ast),
        false,
        ast,
    ))
}

/// A node's value, the setup statements that must run before it, and the span an arrow called
/// in place around them carries.
pub struct Built<'a> {
    pub value: Expression<'a>,
    pub setup: Vec<Statement<'a>>,
    pub span: Span,
}

impl<'a> Built<'a> {
    pub(crate) fn value(value: Expression<'a>, span: Span) -> Self {
        Self {
            value,
            setup: Vec::new(),
            span,
        }
    }

    /// The value with its setup in an arrow called at once, as a node lowered in an expression.
    pub fn in_place(self, ast: &AstBuilder<'a>) -> Expression<'a> {
        if self.setup.is_empty() {
            self.value
        } else {
            iife(ast, self.span, self.setup, self.value)
        }
    }
}

/// Builds a node lowered in place: a template root, a component call or a fragment (whose
/// children carry their own setup, so it has none).
pub fn build_node<'a>(
    ast: &AstBuilder<'a>,
    node: &NodeLayout<'_>,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Built<'a> {
    match node {
        NodeLayout::Template(layout) => build_template(ast, layout, memo, sources),
        NodeLayout::Native(layout) => crate::universal::build(ast, layout, memo, sources),
        NodeLayout::Component(layout) => build_component(ast, layout, memo, sources),
        NodeLayout::Fragment(layout) => {
            let value = build_fragment(ast, layout, memo, sources).in_place(ast);
            Built::value(value, layout.plan.span)
        }
        NodeLayout::Root(key) => {
            let roots = sources.roots;
            sources.nested.built_in_place();
            build_node(ast, &roots[key], memo, sources)
        }
    }
}

/// A template root's value and the setup statements that must run first: `_tmpl$()` alone, or
/// `var _el$ = _tmpl$();`, its walks and its operations, with `_el$` as the value.
fn build_template<'a>(
    ast: &AstBuilder<'a>,
    layout: &RootLayout<'_>,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Built<'a> {
    let span = layout.span;
    let template = if layout.hydrate {
        // `_$getNextElement(_tmpl$)`, or `_$getNextElement()` without a template.
        let arguments = layout.template.as_deref().map_or_else(
            || ArenaVec::new_in(ast),
            |template| {
                ArenaVec::from_value_in(Argument::from(identifier(ast, span, template)), ast)
            },
        );
        call(
            ast,
            span,
            identifier(ast, span, "_$getNextElement"),
            arguments,
        )
    } else {
        let template = layout
            .template
            .as_deref()
            .expect("a cloned root has a template");
        call(
            ast,
            span,
            identifier(ast, span, template),
            ArenaVec::new_in(ast),
        )
    };
    if !layout.has_setup() {
        return Built::value(template, span);
    }
    let element = &layout.element;
    let mut setup = Vec::with_capacity(1 + layout.declarations.len() + layout.operations.len());
    setup.push(var_statement(ast, span, element, template));
    for declaration in &layout.declarations {
        setup.push(walk_statement(ast, declaration));
    }
    for operation in &layout.operations {
        setup.push(match operation {
            Operation::ClaimElement { element } => {
                let argument = Argument::from(identifier(ast, SPAN, element));
                let claim = call(
                    ast,
                    SPAN,
                    identifier(ast, SPAN, "_$claimElement"),
                    ArenaVec::from_value_in(argument, ast),
                );
                Statement::new_expression_statement(SPAN, claim, ast)
            }
            Operation::OwnerContext { element, span } => {
                let span = *span;
                let target =
                    AssignmentTarget::StaticMemberExpression(StaticMemberExpression::boxed(
                        span,
                        identifier(ast, span, element),
                        IdentifierName::new(span, Ident::from_str_in("_$owner", ast), ast),
                        false,
                        ast,
                    ));
                let owner = call(
                    ast,
                    span,
                    identifier(ast, span, "_$getOwner"),
                    ArenaVec::new_in(ast),
                );
                let assignment = Expression::new_assignment_expression(
                    span,
                    AssignmentOperator::Assign,
                    target,
                    owner,
                    ast,
                );
                Statement::new_expression_statement(span, assignment, ast)
            }
            Operation::Insert(insert) => insert_statement(ast, insert, false, memo, "", sources),
            Operation::InsertNode(insert) => node_insert_statement(ast, insert, memo, "", sources),
            Operation::Write(write) => {
                let value = attr_value(ast, write.span, &write.value, sources);
                let element = identifier(ast, write.span, &write.element);
                let write_expression =
                    set_attr(ast, write.span, element, &write.shape, value, None);
                Statement::new_expression_statement(write.span, write_expression, ast)
            }
            Operation::Event(event) => {
                setup.extend(event_statements(ast, event, sources));
                continue;
            }
            Operation::Ref(reference) => {
                setup.extend(ref_statements(ast, reference, "", sources));
                continue;
            }
            Operation::Effect(effect) => effect_statement(ast, effect, sources),
            Operation::Spread(spread) => spread_statement(ast, spread, sources),
        });
    }
    if layout.replay_events {
        let replay = call(
            ast,
            span,
            identifier(ast, span, "_$runHydrationEvents"),
            ArenaVec::new_in(ast),
        );
        setup.push(Statement::new_expression_statement(span, replay, ast));
    }
    Built {
        value: identifier(ast, span, element),
        setup,
        span,
    }
}

fn walk_statement<'a>(ast: &AstBuilder<'a>, declaration: &Declaration) -> Statement<'a> {
    let span = declaration.span;
    let init = match &declaration.init {
        DeclarationInit::Walk(walk) => walk_expression(ast, walk),
        DeclarationInit::Owner => {
            let owner = call(
                ast,
                SPAN,
                identifier(ast, SPAN, "_$getOwner"),
                ArenaVec::new_in(ast),
            );
            return var_statement(ast, SPAN, &declaration.name, owner);
        }
        DeclarationInit::NextMatch { walk, tag } => {
            let mut arguments = ArenaVec::with_capacity_in(2, ast);
            arguments.push(Argument::from(walk_expression(ast, walk)));
            arguments.push(Argument::from(string(ast, walk.span, tag)));
            call(
                ast,
                walk.span,
                identifier(ast, walk.span, "_$getNextMatch"),
                arguments,
            )
        }
        DeclarationInit::NextMarker { start, current } => {
            // `var [end, current] = _$getNextMarker(start.nextSibling);`
            let start = member(ast, span, identifier(ast, span, start), "nextSibling");
            let init = call(
                ast,
                span,
                identifier(ast, span, "_$getNextMarker"),
                ArenaVec::from_value_in(Argument::from(start), ast),
            );
            let mut names = ArenaVec::with_capacity_in(2, ast);
            for name in [&declaration.name, current] {
                names.push(Some(BindingPattern::new_binding_identifier(
                    span,
                    Ident::from_str_in(name, ast),
                    ast,
                )));
            }
            let declarator = VariableDeclarator::new(
                span,
                BindingPattern::new_array_pattern(span, names, None, ast),
                None,
                Some(init),
                false,
                ast,
            );
            return Statement::VariableDeclaration(VariableDeclaration::boxed(
                span,
                VariableDeclarationKind::Var,
                ArenaVec::from_value_in(declarator, ast),
                false,
                ast,
            ));
        }
    };
    var_statement(ast, span, &declaration.name, init)
}

/// `base.firstChild.nextSibling...`; a checked walk's last step is `_$getFirstChild(base,
/// "tag")` or `_$getNextSibling(<walk so far>, "tag")`.
fn walk_expression<'a>(ast: &AstBuilder<'a>, walk: &Walk) -> Expression<'a> {
    let span = walk.span;
    let mut lookup = identifier(ast, span, &walk.base);
    let Some(tag) = &walk.check else {
        if walk.first_child {
            lookup = member(ast, span, lookup, "firstChild");
        }
        for _ in 0..walk.siblings {
            lookup = member(ast, span, lookup, "nextSibling");
        }
        return lookup;
    };
    let helper = if walk.first_child && walk.siblings == 0 {
        "_$getFirstChild"
    } else {
        if walk.first_child {
            lookup = member(ast, span, lookup, "firstChild");
        }
        for _ in 1..walk.siblings {
            lookup = member(ast, span, lookup, "nextSibling");
        }
        "_$getNextSibling"
    };
    let mut arguments = ArenaVec::with_capacity_in(2, ast);
    arguments.push(Argument::from(lookup));
    arguments.push(Argument::from(string(ast, span, tag)));
    call(ast, span, identifier(ast, span, helper), arguments)
}

/// `marker` (and the server-rendered nodes it starts from) as `insert`'s trailing arguments.
fn push_marker<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    arguments: &mut ArenaVec<'a, Argument<'a>>,
    marker: Option<&Marker>,
) {
    match marker {
        Some(Marker::Node(name)) => arguments.push(Argument::from(identifier(ast, span, name))),
        Some(Marker::Null) => {
            arguments.push(Argument::from(Expression::new_null_literal(span, ast)));
        }
        Some(Marker::Hydration { end, current }) => {
            arguments.push(Argument::from(identifier(ast, span, end)));
            arguments.push(Argument::from(identifier(ast, span, current)));
        }
        None => {}
    }
}

/// `_$insert(parent, value, marker)` for a component child (`suffix` ends the helper's local:
/// the universal renderer's in dynamic mode).
pub(crate) fn node_insert_statement<'a>(
    ast: &AstBuilder<'a>,
    insert: &NodeInsert<'_>,
    memo: Option<&str>,
    suffix: &str,
    sources: &mut Sources<'a, '_>,
) -> Statement<'a> {
    let span = insert.span;
    let value = build_node(ast, &insert.node, memo, sources).in_place(ast);
    let mut arguments = ArenaVec::with_capacity_in(4, ast);
    arguments.push(Argument::from(identifier(ast, span, &insert.parent)));
    arguments.push(Argument::from(value));
    push_marker(ast, span, &mut arguments, insert.marker.as_ref());
    let local = format!("_$insert{suffix}");
    let call = call(ast, span, identifier(ast, span, &local), arguments);
    Statement::new_expression_statement(span, call, ast)
}

/// `_$insert(parent, value, marker)` for a hole (`suffix` as [`node_insert_statement`] takes
/// it); `lowered`: a thunk hole's value is a root lowered to an arrow called in place, handed on
/// as that arrow ([`Shape::LoweredCallee`]).
pub(crate) fn insert_statement<'a>(
    ast: &AstBuilder<'a>,
    insert: &InsertCall,
    lowered: bool,
    memo: Option<&str>,
    suffix: &str,
    sources: &mut Sources<'a, '_>,
) -> Statement<'a> {
    let span = insert.span;
    let shape = if lowered {
        &Shape::LoweredCallee
    } else {
        &insert.shape
    };
    let value = match (insert.value, shape) {
        (HoleValue::Source(value), Shape::Thunk) => {
            let (setup, value) = sources.take_returned(value);
            thunk_with(ast, insert.value_span, setup, value)
        }
        (
            HoleValue::Source(value),
            Shape::Raw | Shape::Callee | Shape::LoweredCallee | Shape::Condition { .. },
        ) => hole_value(ast, insert, shape, sources.take(value), memo),
        (HoleValue::Show(ternary), Shape::Thunk) => thunk(
            ast,
            insert.value_span,
            show_ternary(ast, ternary, memo, sources),
        ),
        (
            HoleValue::Show(ternary),
            Shape::Raw | Shape::Callee | Shape::LoweredCallee | Shape::Condition { .. },
        ) => {
            let value = show_ternary(ast, ternary, memo, sources);
            hole_value(ast, insert, shape, value, memo)
        }
    };
    let value = match insert.scope {
        None => value,
        Some(scope) => {
            let span = insert.value_span;
            let value = match scope {
                crate::Scope::Function => value,
                crate::Scope::Call => {
                    thunk(ast, span, call(ast, span, value, ArenaVec::new_in(ast)))
                }
            };
            call(
                ast,
                span,
                identifier(ast, span, "_$scope"),
                ArenaVec::from_value_in(Argument::from(value), ast),
            )
        }
    };
    let mut arguments = ArenaVec::with_capacity_in(5, ast);
    arguments.push(Argument::from(identifier(ast, span, &insert.parent)));
    arguments.push(Argument::from(value));
    push_marker(ast, span, &mut arguments, insert.marker.as_ref());
    if let Some(label) = &insert.label {
        while arguments.len() < 4 {
            arguments.push(Argument::from(identifier(ast, span, "undefined")));
        }
        arguments.push(Argument::from(label_object(ast, span, label)));
    }
    let local = format!("_$insert{suffix}");
    let call = call(ast, span, identifier(ast, span, &local), arguments);
    Statement::new_expression_statement(span, call, ast)
}

fn string_property<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    key: &str,
    value: &str,
) -> ObjectPropertyKind<'a> {
    ObjectPropertyKind::new_object_property(
        span,
        PropertyKind::Init,
        PropertyKey::new_static_identifier(span, Ident::from_str_in(key, ast), ast),
        Expression::new_string_literal(span, Str::from_str_in(value, ast), None, ast),
        false,
        false,
        ast,
    )
}

/// What `insert` receives for a hole.
fn hole_value<'a>(
    ast: &AstBuilder<'a>,
    insert: &InsertCall,
    shape: &Shape,
    value: Expression<'a>,
    memo: Option<&str>,
) -> Expression<'a> {
    let span = insert.value_span;
    match shape {
        Shape::Raw => value,
        Shape::Thunk => unreachable!("taken as returned"),
        Shape::Callee | Shape::LoweredCallee => {
            let Expression::CallExpression(call) = value else {
                unreachable!("a callee hole is a call");
            };
            call.unbox().callee
        }
        Shape::Condition {
            condition,
            memoized,
        } => {
            let mut hoisted = None;
            let value = condition_value(
                ast,
                span,
                value,
                condition,
                memoized.as_deref(),
                memo,
                &mut hoisted,
            );
            match hoisted {
                Some((name, test)) => {
                    let init = memo_thunk(ast, span, test, memo);
                    let statement = var_statement(ast, span, name, init);
                    iife(ast, span, vec![statement], thunk(ast, span, value))
                }
                None => thunk(ast, span, value),
            }
        }
    }
}

/// Babel's `transformCondition` on a hole's value. `hoist` names the memo of an outermost test;
/// nested tests are memoized inline.
pub(crate) fn condition_value<'a, 'n>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    condition: &Condition,
    hoist: Option<&'n str>,
    memo: Option<&str>,
    hoisted: &mut Option<(&'n str, Expression<'a>)>,
) -> Expression<'a> {
    match (condition, value) {
        (
            Condition::Ternary {
                booleanize,
                consequent,
                alternate,
            },
            Expression::ConditionalExpression(conditional),
        ) => {
            let conditional = conditional.unbox();
            let test = if *booleanize {
                not_not(ast, span, conditional.test)
            } else {
                conditional.test
            };
            let test = test_call(ast, span, test, hoist, memo, hoisted);
            let consequent = branch(ast, span, conditional.consequent, consequent, memo);
            let alternate = branch(ast, span, conditional.alternate, alternate, memo);
            Expression::new_conditional_expression(span, test, consequent, alternate, ast)
        }
        (Condition::Chain(inner), Expression::LogicalExpression(logical)) => {
            let logical = logical.unbox();
            let left = condition_value(ast, span, logical.left, inner, hoist, memo, hoisted);
            Expression::new_logical_expression(span, left, logical.operator, logical.right, ast)
        }
        (Condition::And { bool_left }, Expression::LogicalExpression(logical)) => {
            let logical = logical.unbox();
            if *bool_left {
                let test = test_call(ast, span, logical.left, hoist, memo, hoisted);
                Expression::new_logical_expression(
                    span,
                    test,
                    LogicalOperator::And,
                    logical.right,
                    ast,
                )
            } else {
                let left = logical.left.clone_in(ast.allocator());
                let test = test_call(
                    ast,
                    span,
                    not_not(ast, span, logical.left),
                    hoist,
                    memo,
                    hoisted,
                );
                Expression::new_conditional_expression(span, test, logical.right, left, ast)
            }
        }
        (Condition::Unchanged, value) => value,
        (condition, value) => {
            unreachable!("condition {condition:?} planned for another shape: {value:?}")
        }
    }
}

/// A branch that is itself a condition is transformed inline.
fn branch<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    condition: &Option<Box<Condition>>,
    memo: Option<&str>,
) -> Expression<'a> {
    match condition {
        Some(condition) => condition_value(ast, span, value, condition, None, memo, &mut None),
        None => value,
    }
}

/// The memoized test: `_c$()` for the outermost one (its memo hoisted), `memo(() => test)()`
/// inline.
fn test_call<'a, 'n>(
    ast: &AstBuilder<'a>,
    span: Span,
    test: Expression<'a>,
    hoist: Option<&'n str>,
    memo: Option<&str>,
    hoisted: &mut Option<(&'n str, Expression<'a>)>,
) -> Expression<'a> {
    match hoist {
        Some(name) => {
            *hoisted = Some((name, test));
            call(
                ast,
                span,
                identifier(ast, span, name),
                ArenaVec::new_in(ast),
            )
        }
        None => {
            let memo = memo_thunk(ast, span, test, memo);
            call(ast, span, memo, ArenaVec::new_in(ast))
        }
    }
}

/// `memo(() => { return value; })`, or the bare thunk when `memoWrapper` is off.
pub(crate) fn memo_thunk<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    memo: Option<&str>,
) -> Expression<'a> {
    let thunk = thunk(ast, span, value);
    match memo {
        Some(memo) => call(
            ast,
            span,
            identifier(ast, span, memo),
            ArenaVec::from_value_in(Argument::from(thunk), ast),
        ),
        None => thunk,
    }
}

pub(crate) fn not_not<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
) -> Expression<'a> {
    let inner = Expression::new_unary_expression(span, UnaryOperator::LogicalNot, value, ast);
    Expression::new_unary_expression(span, UnaryOperator::LogicalNot, inner, ast)
}

fn arrow<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    body: ArenaBox<'a, FunctionBody<'a>>,
) -> Expression<'a> {
    let params = FormalParameters::boxed(
        span,
        FormalParameterKind::ArrowFormalParameters,
        ArenaVec::new_in(ast),
        None,
        ast,
    );
    Expression::new_arrow_function_expression(
        span,
        false,
        None,
        params,
        None,
        ArrowFunctionBody::FunctionBody(body),
        ast,
    )
}

/// `() => { return value; }`, every node spanned `span`.
pub(crate) fn thunk<'a>(ast: &AstBuilder<'a>, span: Span, value: Expression<'a>) -> Expression<'a> {
    arrow(ast, span, return_body(ast, span, Vec::new(), value))
}

/// `() => { ...setup; return value; }`, the generated nodes spanned `span`.
pub(crate) fn thunk_with<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    setup: Vec<Statement<'a>>,
    value: Expression<'a>,
) -> Expression<'a> {
    arrow(ast, span, return_body(ast, span, setup, value))
}

/// `{ ...statements; return value; }` as a function body spanned `span`.
pub fn return_body<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    statements: Vec<Statement<'a>>,
    value: Expression<'a>,
) -> ArenaBox<'a, FunctionBody<'a>> {
    let mut body = ArenaVec::with_capacity_in(statements.len() + 1, ast);
    body.extend(statements);
    body.push(Statement::new_return_statement(span, Some(value), ast));
    FunctionBody::boxed(span, ArenaVec::new_in(ast), body, ast)
}

/// `(() => { ...setup; return value; })()`, every node spanned `span`.
pub fn iife<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    setup: Vec<Statement<'a>>,
    value: Expression<'a>,
) -> Expression<'a> {
    let arrow = arrow(ast, span, return_body(ast, span, setup, value));
    call(ast, span, arrow, ArenaVec::new_in(ast))
}

/// The helper imports, then the template declarations, for the top of the module.
pub fn build_prelude<'a>(
    ast: &AstBuilder<'a>,
    imports: &Imports,
    layout: &Layout<'_>,
) -> Vec<Statement<'a>> {
    let span = Span::new(0, 0);
    let mut statements = Vec::with_capacity(layout.templates.len() + 4);
    for import in imports.sorted() {
        let specifier = ImportDeclarationSpecifier::new_import_specifier(
            span,
            ModuleExportName::new_identifier_name(
                span,
                Ident::from_str_in(&import.imported, ast),
                ast,
            ),
            BindingIdentifier::new(span, Ident::from_str_in(&import.local, ast), ast),
            ImportOrExportKind::Value,
            ast,
        );
        statements.push(Statement::ImportDeclaration(ImportDeclaration::boxed(
            span,
            Some(ArenaVec::from_value_in(specifier, ast)),
            StringLiteral::new(span, Str::from_str_in(&import.module, ast), None, ast),
            None,
            None,
            ImportOrExportKind::Value,
            ast,
        )));
    }
    for template in &layout.templates {
        // The raw text is printed as is: escape the template delimiters, keep the cooked HTML.
        let raw = template
            .html
            .replace('\\', "\\\\")
            .replace('`', "\\`")
            .replace("${", "\\${");
        let element = TemplateElement::new(
            span,
            TemplateElementValue {
                raw: Str::from_str_in(&raw, ast),
                cooked: Some(Str::from_str_in(&template.html, ast).into()),
            },
            true,
            ast,
        );
        let literal = Expression::new_template_literal(
            span,
            ArenaVec::from_value_in(element, ast),
            ArenaVec::new_in(ast),
            ast,
        );
        let mut arguments = ArenaVec::with_capacity_in(2, ast);
        arguments.push(Argument::from(literal));
        if let Some(flag) = template.flag {
            arguments.push(Argument::from(Expression::new_numeric_literal(
                span,
                f64::from(flag),
                None,
                ast,
            )));
        }
        let init = Expression::new_call_expression_with_pure(
            span,
            identifier(ast, span, "_$template"),
            None,
            arguments,
            false,
            true,
            ast,
        );
        statements.push(var_statement(ast, span, &template.name, init));
    }
    statements
}

/// `when ? <>children</> : fallback` for a lowered `<Show>`, `void 0` for a missing part, every
/// generated node spanned like the element; the consequent's fragment is its own root, built
/// from this root's expressions, and a callback's body one built from the callback's.
// Matches on oxc's `ArrowFunctionBody` fall back for every expression; the lint is for plan
// enums.
#[allow(clippy::wildcard_enum_match_arm)]
pub(crate) fn show_ternary<'a>(
    ast: &AstBuilder<'a>,
    ternary: &solid_plan::ShowTernary,
    memo: Option<&str>,
    sources: &mut Sources<'a, '_>,
) -> Expression<'a> {
    let span = ternary.span;
    let void = || {
        let zero = Expression::new_numeric_literal(span, 0.0, None, ast);
        Expression::new_unary_expression(span, UnaryOperator::Void, zero, ast)
    };
    let test = sources.take(ternary.when);
    let consequent = match (ternary.body, &ternary.callback) {
        (Some(key), Some(callback)) => {
            // The callback's body, each `u()` a copy of `when`, built from its own containers.
            let copy = test.clone_in(ast.allocator());
            // An enclosing callback's `u()` reads are copies of its `when` in here too.
            let Expression::ArrowFunctionExpression(arrow) =
                without_wrappers(sources.remove(callback.callback))
            else {
                unreachable!("planned as an arrow");
            };
            let mut body = match arrow.unbox().body {
                ArrowFunctionBody::FunctionBody(_) => unreachable!("planned with a JSX body"),
                body => without_wrappers(body.into_expression()),
            };
            let roots = sources.roots;
            sources.nested.built_in_place();
            let mut body_sources = Sources {
                allocator: sources.allocator,
                expressions: take_sources(&mut body, ast),
                shells: FxHashMap::default(),
                nested: &mut *sources.nested,
                nested_roots: sources.nested_roots.clone(),
                extents: sources.extents,
                roots,
                this_names: sources.this_names,
                substitution: None,
            };
            body_sources.substitution = Some((copy, callback.calls.clone(), callback.bare.clone()));
            build_node(ast, &roots[&key], memo, &mut body_sources).in_place(ast)
        }
        (Some(key), None) => {
            let roots = sources.roots;
            sources.nested.built_in_place();
            build_node(ast, &roots[&key], memo, sources).in_place(ast)
        }
        (None, _) => void(),
    };
    let alternate = match ternary.fallback {
        Some(fallback) => sources.take(fallback),
        None => void(),
    };
    Expression::new_conditional_expression(span, test, consequent, alternate, ast)
}

/// An expression through parentheses and the TypeScript wrappers a `<Show>` callback may
/// carry.
// Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
fn without_wrappers(mut expression: Expression<'_>) -> Expression<'_> {
    loop {
        expression = match expression {
            Expression::ParenthesizedExpression(inner) => inner.unbox().expression,
            Expression::TSAsExpression(inner) => inner.unbox().expression,
            Expression::TSSatisfiesExpression(inner) => inner.unbox().expression,
            Expression::TSNonNullExpression(inner) => inner.unbox().expression,
            other => return other,
        };
    }
}

/// `{ name, loc }` for `sourceNames.bindings`.
pub(crate) fn label_object<'a>(ast: &AstBuilder<'a>, span: Span, label: &Label) -> Expression<'a> {
    let mut properties = ArenaVec::with_capacity_in(2, ast);
    properties.push(string_property(ast, span, "name", &label.name));
    if let Some(loc) = &label.loc {
        properties.push(string_property(ast, span, "loc", loc));
    }
    Expression::new_object_expression(span, properties, ast)
}

pub(crate) fn string<'a>(ast: &AstBuilder<'a>, span: Span, value: &str) -> Expression<'a> {
    Expression::new_string_literal(span, Str::from_str_in(value, ast), None, ast)
}

pub(crate) fn take<'a>(sources: &mut Sources<'a, '_>, value: ExprRef) -> Expression<'a> {
    sources.take(value)
}

/// The expression an attribute writes.
pub(crate) fn attr_value<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: &AttrValue,
    sources: &mut Sources<'a, '_>,
) -> Expression<'a> {
    match value {
        AttrValue::Source(source) => take(sources, *source),
        AttrValue::Text(text) => string(ast, span, text),
        AttrValue::True => Expression::new_boolean_literal(span, true, ast),
        AttrValue::Folded(value, source) => {
            // A folded value replaces its expression (and the roots in it), keeping its span.
            let span = sources.span_of(*source);
            folded(ast, span, value)
        }
        AttrValue::Object {
            source,
            keep,
            folds,
        } => sources.take_object(*source, keep.as_deref(), folds),
        AttrValue::Part {
            container,
            value,
            fold,
        } => {
            let part = sources.take_part(*container, *value);
            match fold {
                Some(fold) => apply_fold(ast, part, fold),
                None => part,
            }
        }
        AttrValue::NoInline(inner, span) => {
            let span = *span;
            let (setup, value) = match &**inner {
                // A string style is written as a template literal, its text the raw value.
                AttrValue::Text(text) => {
                    let quasi = TemplateElement::new(
                        SPAN,
                        TemplateElementValue {
                            raw: Str::from_str_in(text, ast),
                            cooked: Some(Str::from_str_in(text, ast).into()),
                        },
                        true,
                        ast,
                    );
                    let literal = Expression::new_template_literal(
                        span,
                        ArenaVec::from_value_in(quasi, ast),
                        ArenaVec::new_in(ast),
                        ast,
                    );
                    (Vec::new(), literal)
                }
                AttrValue::Source(source) => sources.take_returned(*source),
                inner @ (AttrValue::True
                | AttrValue::Folded(..)
                | AttrValue::Object { .. }
                | AttrValue::Part { .. }
                | AttrValue::NoInline(..)) => (Vec::new(), attr_value(ast, span, inner, sources)),
            };
            iife(ast, span, setup, value)
        }
    }
}

/// A value as Babel folds it in place: a literal spanned like it, or a nested object with its
/// values folded.
// Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
fn apply_fold<'a>(
    ast: &AstBuilder<'a>,
    mut value: Expression<'a>,
    fold: &solid_plan::Fold,
) -> Expression<'a> {
    match fold {
        solid_plan::Fold::Literal(literal) => folded(ast, oxc_span::GetSpan::span(&value), literal),
        solid_plan::Fold::Object(folds) => {
            let Expression::ObjectExpression(object) = &mut value else {
                unreachable!("planned as an object");
            };
            for (index, fold) in folds {
                let ObjectPropertyKind::ObjectProperty(property) =
                    &mut object.properties[*index as usize]
                else {
                    unreachable!("a spread does not fold");
                };
                let inner = property.value.take_in(ast);
                property.value = apply_fold(ast, inner, fold);
            }
            value
        }
    }
}

/// A confident value as the literal Babel folds it to, spanned like its expression.
fn folded<'a>(ast: &AstBuilder<'a>, span: Span, value: &Confident) -> Expression<'a> {
    match value {
        Confident::Str(text) => string(ast, span, text),
        Confident::Num(value) => Expression::new_numeric_literal(span, *value, None, ast),
        Confident::Bool(value) => Expression::new_boolean_literal(span, *value, ast),
    }
}

pub(crate) fn call_named<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: &str,
    arguments: Vec<Expression<'a>>,
) -> Expression<'a> {
    let mut list = ArenaVec::with_capacity_in(arguments.len(), ast);
    list.extend(arguments.into_iter().map(Argument::from));
    call(ast, span, identifier(ast, span, callee), list)
}

/// `object.name`, or `object["name"]` when the name is not an identifier (`prop:max-length`).
fn member_target<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    object: Expression<'a>,
    name: &str,
) -> AssignmentTarget<'a> {
    if !oxc_syntax::identifier::is_identifier_name(name) {
        return AssignmentTarget::ComputedMemberExpression(ComputedMemberExpression::boxed(
            span,
            object,
            string(ast, span, name),
            false,
            ast,
        ));
    }
    AssignmentTarget::StaticMemberExpression(StaticMemberExpression::boxed(
        span,
        object,
        IdentifierName::new(span, Ident::from_str_in(name, ast), ast),
        false,
        ast,
    ))
}

fn assign<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    target: AssignmentTarget<'a>,
    value: Expression<'a>,
) -> Expression<'a> {
    Expression::new_assignment_expression(span, AssignmentOperator::Assign, target, value, ast)
}

/// Babel's `setAttr` for a decided shape.
// Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
fn set_attr<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    element: Expression<'a>,
    shape: &WriteShape,
    value: Expression<'a>,
    prev: Option<Expression<'a>>,
) -> Expression<'a> {
    let coalesced = |value: Expression<'a>, coalesce: bool| {
        if coalesce {
            Expression::new_logical_expression(
                span,
                value,
                LogicalOperator::Coalesce,
                string(ast, span, ""),
                ast,
            )
        } else {
            value
        }
    };
    match shape {
        WriteShape::Style | WriteShape::ClassName => {
            let helper = if *shape == WriteShape::Style {
                "_$style"
            } else {
                "_$className"
            };
            let mut arguments = vec![element, value];
            arguments.extend(prev);
            call_named(ast, span, helper, arguments)
        }
        WriteShape::Data => assign(ast, span, member_target(ast, span, element, "data"), value),
        WriteShape::SetProperty(name) => call_named(
            ast,
            span,
            "_$setProperty",
            vec![element, string(ast, span, name), value],
        ),
        WriteShape::Member { name, coalesce } => {
            let value = coalesced(value, *coalesce);
            assign(ast, span, member_target(ast, span, element, name), value)
        }
        WriteShape::Stateful { name, coalesce } => {
            let value = coalesced(value, *coalesce);
            call_named(
                ast,
                span,
                "_$setStatefulProperty",
                vec![element, string(ast, span, name), value],
            )
        }
        WriteShape::SetAttributeNs { namespace, name } => call_named(
            ast,
            span,
            "_$setAttributeNS",
            vec![
                element,
                string(ast, span, namespace),
                string(ast, span, name),
                value,
            ],
        ),
        WriteShape::SetAttribute(name) => call_named(
            ast,
            span,
            "_$setAttribute",
            vec![element, string(ast, span, name), value],
        ),
        WriteShape::StyleProperty { name, unwrap } => {
            // `x = v` writes `v`.
            let value = match value {
                Expression::AssignmentExpression(assignment) if *unwrap => assignment.unbox().right,
                value => value,
            };
            call_named(
                ast,
                span,
                "_$setStyleProperty",
                vec![element, string(ast, span, name), value],
            )
        }
        WriteShape::ClassToggle { name, coerce } => {
            let value = if *coerce {
                not_not(ast, span, value)
            } else {
                value
            };
            let toggle = member(ast, span, member(ast, span, element, "classList"), "toggle");
            call_with(ast, span, toggle, vec![string(ast, span, name), value])
        }
    }
}

/// `() => value` with a concise body.
fn concise_thunk<'a>(ast: &AstBuilder<'a>, span: Span, value: Expression<'a>) -> Expression<'a> {
    let params = FormalParameters::boxed(
        span,
        FormalParameterKind::ArrowFormalParameters,
        ArenaVec::new_in(ast),
        None,
        ast,
    );
    let statement = Statement::new_expression_statement(span, value, ast);
    let body = FunctionBody::boxed(
        span,
        ArenaVec::new_in(ast),
        ArenaVec::from_value_in(statement, ast),
        ast,
    );
    let mut arrow = ArrowFunctionExpression::boxed(
        span,
        false,
        None,
        params,
        None,
        ArrowFunctionBody::FunctionBody(body),
        ast,
    );
    // Concise: the single expression statement is the body.
    let ArrowFunctionBody::FunctionBody(body) = &mut arrow.body else {
        unreachable!("built with a function body");
    };
    let Some(Statement::ExpressionStatement(statement)) = body.statements.pop() else {
        unreachable!("one expression statement");
    };
    arrow.body = ArrowFunctionBody::from(statement.unbox().expression);
    Expression::ArrowFunctionExpression(arrow)
}

/// `_$strictHandler(() => handler)` in dev, for a handler that reads when bound.
fn strict<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    handler: Expression<'a>,
    wrap: bool,
) -> Expression<'a> {
    if !wrap {
        return handler;
    }
    let thunk = concise_thunk(ast, span, handler);
    call_named(ast, span, "_$strictHandler", vec![thunk])
}

pub(crate) fn parameter<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    pattern: BindingPattern<'a>,
) -> FormalParameter<'a> {
    FormalParameter::new(
        span,
        ArenaVec::new_in(ast),
        pattern,
        None,
        None,
        false,
        None,
        false,
        false,
        ast,
    )
}

pub(crate) fn named_pattern<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
) -> BindingPattern<'a> {
    BindingPattern::new_binding_identifier(span, Ident::from_str_in(name, ast), ast)
}

/// `(params) => { ...statements }`.
pub(crate) fn arrow_with<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    params: Vec<FormalParameter<'a>>,
    statements: Vec<Statement<'a>>,
) -> Expression<'a> {
    let mut items = ArenaVec::with_capacity_in(params.len(), ast);
    items.extend(params);
    let params = FormalParameters::boxed(
        span,
        FormalParameterKind::ArrowFormalParameters,
        items,
        None,
        ast,
    );
    let mut body = ArenaVec::with_capacity_in(statements.len(), ast);
    body.extend(statements);
    let body = FunctionBody::boxed(span, ArenaVec::new_in(ast), body, ast);
    Expression::new_arrow_function_expression(
        span,
        false,
        None,
        params,
        None,
        ArrowFunctionBody::FunctionBody(body),
        ast,
    )
}

fn event_statements<'a>(
    ast: &AstBuilder<'a>,
    event: &EventCall,
    sources: &mut Sources<'a, '_>,
) -> Vec<Statement<'a>> {
    let span = event.span;
    let bound = matches!(
        event.form,
        EventForm::DelegatedBound { .. } | EventForm::ListenerBound { .. }
    );
    let (handler, data_value) = if bound {
        let (handler, data) = sources.take_bound(event.value);
        (handler, data)
    } else {
        (take(sources, event.value), None)
    };
    let element = || identifier(ast, span, &event.element);
    let statement = |expression| Statement::new_expression_statement(span, expression, ast);
    let delegated = |property: String, value| {
        statement(assign(
            ast,
            span,
            member_target(ast, span, element(), &property),
            value,
        ))
    };
    let listener = |value| {
        let callee = member(ast, span, element(), "addEventListener");
        statement(call_with(
            ast,
            span,
            callee,
            vec![string(ast, span, &event.event), value],
        ))
    };
    let helper = |value, delegated: bool| {
        let mut arguments = vec![element(), string(ast, span, &event.event), value];
        if delegated {
            arguments.push(Expression::new_boolean_literal(span, true, ast));
        }
        statement(call_named(ast, span, "_$addEvent", arguments))
    };
    match &event.form {
        EventForm::DelegatedBound { strict: wrap, data } => {
            let bound = handler;
            let mut statements = vec![delegated(
                format!("_$${}", event.event),
                strict(ast, span, bound, *wrap),
            )];
            if let (Some(wrap), Some(data_value)) = (data, data_value) {
                statements.push(delegated(
                    format!("_$${}Data", event.event),
                    strict(ast, span, data_value, *wrap),
                ));
            }
            statements
        }
        EventForm::Delegated => vec![delegated(format!("_$${}", event.event), handler)],
        EventForm::DelegatedHelper { strict: wrap } => {
            vec![helper(strict(ast, span, handler, *wrap), true)]
        }
        EventForm::ListenerBound { data, strict: wrap } => {
            let bound = handler;
            let value = match (data, data_value) {
                (true, Some(data_value)) => {
                    // `e => handler(data, e)`, the data read at dispatch.
                    let call = call_with(
                        ast,
                        span,
                        bound,
                        vec![data_value, identifier(ast, span, "e")],
                    );
                    arrow_with(
                        ast,
                        span,
                        vec![parameter(ast, span, named_pattern(ast, span, "e"))],
                        vec![Statement::new_return_statement(span, Some(call), ast)],
                    )
                }
                _ => strict(ast, span, bound, *wrap),
            };
            vec![listener(value)]
        }
        EventForm::Listener => vec![listener(handler)],
        EventForm::Helper { strict: wrap } => {
            vec![helper(strict(ast, span, handler, *wrap), false)]
        }
    }
}

/// `[handler, data]` taken apart.
fn array_parts(value: Expression<'_>) -> (Expression<'_>, Option<Expression<'_>>) {
    let Expression::ArrayExpression(array) = value else {
        unreachable!("a bound handler is an array");
    };
    let mut elements = array.unbox().elements.into_iter();
    let handler = elements
        .next()
        .and_then(element_expression)
        .expect("a bound handler has a handler");
    let data = elements.next().and_then(element_expression);
    (handler, data)
}

fn element_expression(element: ArrayExpressionElement<'_>) -> Option<Expression<'_>> {
    element
        .as_expression()
        .is_some()
        .then(|| element.into_expression())
}

pub(crate) fn call_with<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: Expression<'a>,
    arguments: Vec<Expression<'a>>,
) -> Expression<'a> {
    let mut list = ArenaVec::with_capacity_in(arguments.len(), ast);
    list.extend(arguments.into_iter().map(Argument::from));
    call(ast, span, callee, list)
}

// Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
pub(crate) fn ref_statements<'a>(
    ast: &AstBuilder<'a>,
    reference: &RefCall,
    suffix: &str,
    sources: &mut Sources<'a, '_>,
) -> Vec<Statement<'a>> {
    let span = reference.span;
    let mut value = take(sources, reference.value);
    // `ref={el!}` and `ref={el as T}` write to `el`.
    loop {
        value = match value {
            Expression::TSNonNullExpression(inner) => inner.unbox().expression,
            Expression::TSAsExpression(inner) => inner.unbox().expression,
            other => break value = other,
        };
    }
    // A target holding JSX: its object and key into temps, the member of the temps read.
    let mut temps = Vec::new();
    if !reference.temp_ids.is_empty() {
        (temps, value) = solid_props::target_temps(ast, span, value, &reference.temp_ids);
    }
    let element = || identifier(ast, span, &reference.element);
    let local = format!("_$ref{suffix}");
    let apply = |target: Expression<'a>| {
        call_named(ast, span, &local, vec![thunk(ast, span, target), element()])
    };
    let statement = |expression| Statement::new_expression_statement(span, expression, ast);
    let Some(ref_id) = &reference.ref_id else {
        return vec![statement(apply(value))];
    };
    let fallback = matches!(
        reference.kind,
        RefKind::Assignable | RefKind::AssignableOnce { .. }
    )
    .then(|| assignment_fallback(ast, span, &value, element()));
    let declaration = var_statement(ast, span, ref_id, value);
    let typeof_ref = Expression::new_binary_expression(
        span,
        Expression::new_unary_expression(
            span,
            UnaryOperator::Typeof,
            identifier(ast, span, ref_id),
            ast,
        ),
        BinaryOperator::StrictEquality,
        string(ast, span, "function"),
        ast,
    );
    let is_array = call_with(
        ast,
        span,
        member(ast, span, identifier(ast, span, "Array"), "isArray"),
        vec![identifier(ast, span, ref_id)],
    );
    let callable =
        Expression::new_logical_expression(span, typeof_ref, LogicalOperator::Or, is_array, ast);
    let applied = apply(identifier(ast, span, ref_id));
    let test = match fallback {
        Some(fallback) => {
            Expression::new_conditional_expression(span, callable, applied, fallback, ast)
        }
        None => {
            Expression::new_logical_expression(span, callable, LogicalOperator::And, applied, ast)
        }
    };
    temps.extend([declaration, statement(test)]);
    temps
}

/// `target = element` for an assignable ref, guarded when the member is optional.
#[allow(clippy::wildcard_enum_match_arm)]
pub(crate) fn assignment_fallback<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: &Expression<'a>,
    element: Expression<'a>,
) -> Expression<'a> {
    let allocator = ast.allocator();
    match value {
        Expression::Identifier(identifier) => assign(
            ast,
            span,
            AssignmentTarget::AssignmentTargetIdentifier(IdentifierReference::boxed(
                identifier.span,
                identifier.name,
                ast,
            )),
            element,
        ),
        Expression::StaticMemberExpression(member) if member.optional => {
            let Expression::Identifier(object) = &member.object else {
                unreachable!("planned only with an identifier object");
            };
            let test = not_not(ast, span, identifier(ast, span, &object.name));
            let mut target = member.clone_in(allocator);
            target.optional = false;
            let assignment = assign(
                ast,
                span,
                AssignmentTarget::StaticMemberExpression(target),
                element,
            );
            Expression::new_logical_expression(span, test, LogicalOperator::And, assignment, ast)
        }
        Expression::StaticMemberExpression(member) => assign(
            ast,
            span,
            AssignmentTarget::StaticMemberExpression(member.clone_in(allocator)),
            element,
        ),
        Expression::ComputedMemberExpression(member) => assign(
            ast,
            span,
            AssignmentTarget::ComputedMemberExpression(member.clone_in(allocator)),
            element,
        ),
        // `ref={a?.b}` on a component: `!!a && (a.b = r$)`.
        Expression::ChainExpression(chain) => {
            let Some(member) = solid_plan::guarded_ref_member(chain) else {
                unreachable!("planned only for an optional member");
            };
            let Expression::Identifier(object) = &member.object else {
                unreachable!("planned only with an identifier object");
            };
            let test = not_not(ast, span, identifier(ast, span, &object.name));
            let mut target = member.clone_in(allocator);
            target.optional = false;
            let assignment = assign(
                ast,
                span,
                AssignmentTarget::StaticMemberExpression(target),
                element,
            );
            Expression::new_logical_expression(span, test, LogicalOperator::And, assignment, ast)
        }
        _ => unreachable!("planned as assignable"),
    }
}

/// The root's effect: one binding with `(_v$, _$p)`, or several in a keyed values object.
fn effect_statement<'a>(
    ast: &AstBuilder<'a>,
    effect: &EffectCall,
    sources: &mut Sources<'a, '_>,
) -> Statement<'a> {
    let claims = || {
        effect.claims.iter().map(|element| {
            let mut arguments = vec![identifier(ast, SPAN, element)];
            if let Some(owner) = &effect.owner {
                arguments.push(identifier(ast, SPAN, owner));
            }
            Statement::new_expression_statement(
                SPAN,
                call_named(ast, SPAN, "_$claimElement", arguments),
                ast,
            )
        })
    };
    let read = |slot: &crate::EffectSlot, value: Expression<'a>| {
        let value = if slot.negate {
            not_not(ast, slot.span, value)
        } else {
            value
        };
        if slot.read_shallow {
            call_named(ast, slot.span, "_$readShallow", vec![value])
        } else {
            value
        }
    };
    let (span, getter, setter) = if let [slot] = effect.slots.as_slice() {
        let span = slot.span;
        let use_prev = slot.key == "class" || slot.key == "style";
        let value = read(slot, attr_value(ast, span, &slot.value, sources));
        let called = slot.called_function && !slot.read_shallow;
        let getter = wrap_for_effect(ast, span, value, called);
        let prev = use_prev.then(|| identifier(ast, span, "_$p"));
        let write = set_attr(
            ast,
            span,
            identifier(ast, span, &slot.element),
            &slot.shape,
            identifier(ast, span, "_v$"),
            prev,
        );
        let mut body = vec![Statement::new_expression_statement(span, write, ast)];
        body.extend(claims());
        let mut params = vec![parameter(ast, span, named_pattern(ast, span, "_v$"))];
        if use_prev {
            params.push(parameter(ast, span, named_pattern(ast, span, "_$p")));
        }
        (span, getter, arrow_with(ast, span, params, body))
    } else {
        let span = effect.span;
        let held = effect
            .slots
            .iter()
            .any(|slot| slot.stateful)
            .then(|| numbered_id(effect.slots.len()));
        let mut values = ArenaVec::with_capacity_in(effect.slots.len() + 1, ast);
        let mut statements = Vec::with_capacity(effect.slots.len());
        let mut names = Vec::with_capacity(effect.slots.len() + 1);
        for (index, slot) in effect.slots.iter().enumerate() {
            let name = numbered_id(index);
            let slot_span = slot.span;
            let value = read(slot, attr_value(ast, slot_span, &slot.value, sources));
            values.push(property(ast, slot_span, &name, value));
            let element = identifier(ast, slot_span, &slot.element);
            let current = || identifier(ast, slot_span, &name);
            let statement = if slot.key == "class" || slot.key == "style" || slot.stateful {
                let write = set_attr(
                    ast,
                    slot_span,
                    element,
                    &slot.shape,
                    current(),
                    Some(previous(ast, slot_span, &name)),
                );
                if slot.stateful {
                    // Skip an unchanged write while the effect reads a held value (#4872).
                    let changed = Expression::new_binary_expression(
                        slot_span,
                        current(),
                        BinaryOperator::StrictInequality,
                        previous(ast, slot_span, &name),
                        ast,
                    );
                    let held = held.as_deref().expect("a stateful slot holds");
                    let not_held = Expression::new_unary_expression(
                        slot_span,
                        UnaryOperator::LogicalNot,
                        identifier(ast, slot_span, held),
                        ast,
                    );
                    let guard = Expression::new_logical_expression(
                        slot_span,
                        changed,
                        LogicalOperator::Or,
                        not_held,
                        ast,
                    );
                    Expression::new_logical_expression(
                        slot_span,
                        guard,
                        LogicalOperator::And,
                        write,
                        ast,
                    )
                } else {
                    write
                }
            } else {
                let changed = if slot.key == "textContent" {
                    let not_prev = Expression::new_unary_expression(
                        slot_span,
                        UnaryOperator::LogicalNot,
                        identifier(ast, slot_span, "_p$"),
                        ast,
                    );
                    let compare = Expression::new_binary_expression(
                        slot_span,
                        current(),
                        BinaryOperator::StrictInequality,
                        member(ast, slot_span, identifier(ast, slot_span, "_p$"), &name),
                        ast,
                    );
                    Expression::new_logical_expression(
                        slot_span,
                        not_prev,
                        LogicalOperator::Or,
                        compare,
                        ast,
                    )
                } else {
                    Expression::new_binary_expression(
                        slot_span,
                        current(),
                        BinaryOperator::StrictInequality,
                        previous(ast, slot_span, &name),
                        ast,
                    )
                };
                let write = set_attr(ast, slot_span, element, &slot.shape, current(), None);
                Expression::new_logical_expression(
                    slot_span,
                    changed,
                    LogicalOperator::And,
                    write,
                    ast,
                )
            };
            statements.push(Statement::new_expression_statement(
                slot_span, statement, ast,
            ));
            names.push(name);
        }
        if let Some(held) = &held {
            values.push(property(
                ast,
                span,
                held,
                call_named(ast, span, "_$heldRead", Vec::new()),
            ));
            names.push(held.clone());
        }
        statements.extend(claims());
        let object = Expression::new_object_expression(span, values, ast);
        let getter = thunk(ast, span, object);
        let mut keys = ArenaVec::with_capacity_in(names.len(), ast);
        keys.extend(names.iter().map(|name| {
            BindingProperty::new(
                span,
                PropertyKey::new_static_identifier(span, Ident::from_str_in(name, ast), ast),
                named_pattern(ast, span, name),
                true,
                ast,
            )
        }));
        let pattern = BindingPattern::new_object_pattern(span, keys, None, ast);
        let params = vec![
            parameter(ast, span, pattern),
            parameter(ast, span, named_pattern(ast, span, "_p$")),
        ];
        (span, getter, arrow_with(ast, span, params, statements))
    };
    let mut arguments = vec![getter, setter];
    if let Some(label) = &effect.label {
        arguments.push(label_object(ast, span, label));
    }
    Statement::new_expression_statement(span, call_named(ast, span, &effect.local, arguments), ast)
}

/// `_$spread(el, props, skipChildren[, undefined, tag[, location]])`: the attributes in source
/// order, the props written since the last spread flushed into an object at it; one source as
/// it is, several as an array.
fn spread_statement<'a>(
    ast: &AstBuilder<'a>,
    spread: &crate::SpreadCall<'_>,
    sources: &mut Sources<'a, '_>,
) -> Statement<'a> {
    use solid_plan::{SpreadEntry, SpreadForm, SpreadValue};
    use solid_props::{getter, init_property};
    let mut objects: Vec<Expression<'a>> = Vec::new();
    let mut running = ArenaVec::new_in(ast);
    let mut keys = spread.keys.iter();
    for entry in &spread.spread.entries {
        match entry {
            SpreadEntry::Source {
                value, span, form, ..
            } => {
                let span = *span;
                if !running.is_empty() {
                    let properties = std::mem::replace(&mut running, ArenaVec::new_in(ast));
                    objects.push(Expression::new_object_expression(span, properties, ast));
                }
                objects.push(match form {
                    SpreadForm::Raw => take(sources, *value),
                    SpreadForm::Thunk => {
                        let (setup, value) = sources.take_returned(*value);
                        thunk_with(ast, span, setup, value)
                    }
                    SpreadForm::Callee => {
                        let Expression::CallExpression(call) = take(sources, *value) else {
                            unreachable!("planned as a call");
                        };
                        call.unbox().callee
                    }
                    SpreadForm::Marked => {
                        let property = ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
                            span,
                            take(sources, *value),
                            ast,
                        ));
                        Expression::new_object_expression(
                            span,
                            ArenaVec::from_value_in(property, ast),
                            ast,
                        )
                    }
                });
            }
            SpreadEntry::Prop { span, value, .. } => {
                let span = *span;
                let key = keys.next().expect("a key for every prop");
                let style = spread.wrap_style && key == "style";
                running.push(match value {
                    SpreadValue::Bare => init_property(
                        ast,
                        span,
                        key,
                        Expression::new_boolean_literal(span, true, ast),
                    ),
                    SpreadValue::Text(text) if style => {
                        let quasi = TemplateElement::new(
                            SPAN,
                            TemplateElementValue {
                                raw: Str::from_str_in(text, ast),
                                cooked: Some(Str::from_str_in(text, ast).into()),
                            },
                            true,
                            ast,
                        );
                        let literal = Expression::new_template_literal(
                            span,
                            ArenaVec::from_value_in(quasi, ast),
                            ArenaVec::new_in(ast),
                            ast,
                        );
                        getter(
                            ast,
                            span,
                            key,
                            Vec::new(),
                            iife(ast, span, Vec::new(), literal),
                        )
                    }
                    SpreadValue::Text(text) => {
                        init_property(ast, span, key, string(ast, span, text))
                    }
                    SpreadValue::Expression { value, .. } if style => {
                        let (setup, value) = sources.take_returned(*value);
                        getter(ast, span, key, Vec::new(), iife(ast, span, setup, value))
                    }
                    SpreadValue::Expression {
                        value,
                        dynamic: true,
                        ..
                    } => {
                        let (setup, value) = sources.take_returned(*value);
                        getter(ast, span, key, setup, value)
                    }
                    SpreadValue::Expression {
                        value,
                        dynamic: false,
                        ..
                    } => init_property(ast, span, key, take(sources, *value)),
                });
            }
            // The DOM keys nothing by `$key`.
            SpreadEntry::Key { .. } => {}
        }
    }
    if !running.is_empty() {
        objects.push(Expression::new_object_expression(SPAN, running, ast));
    }
    let props = if objects.len() == 1 {
        objects.pop().expect("one source")
    } else {
        let mut elements = ArenaVec::with_capacity_in(objects.len(), ast);
        elements.extend(objects.into_iter().map(ArrayExpressionElement::from));
        Expression::new_array_expression(SPAN, elements, ast)
    };
    let mut arguments = vec![
        identifier(ast, SPAN, &spread.element),
        props,
        Expression::new_boolean_literal(SPAN, spread.skip_children, ast),
    ];
    if let Some(label) = &spread.label {
        arguments.push(identifier(ast, SPAN, "undefined"));
        arguments.push(string(ast, SPAN, &label.name));
        if let Some(loc) = &label.loc {
            arguments.push(string(ast, SPAN, loc));
        }
    }
    Statement::new_expression_statement(SPAN, call_named(ast, SPAN, "_$spread", arguments), ast)
}

/// `_p$?.name`.
pub(crate) fn previous<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Expression<'a> {
    let member = StaticMemberExpression::boxed(
        span,
        identifier(ast, span, "_p$"),
        IdentifierName::new(span, Ident::from_str_in(name, ast), ast),
        true,
        ast,
    );
    Expression::new_chain_expression(span, ChainElement::StaticMemberExpression(member), ast)
}

/// `name: value`.
fn property<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    value: Expression<'a>,
) -> ObjectPropertyKind<'a> {
    ObjectPropertyKind::new_object_property(
        span,
        PropertyKind::Init,
        PropertyKey::new_static_identifier(span, Ident::from_str_in(name, ast), ast),
        value,
        false,
        false,
        ast,
    )
}

/// Babel's `wrapForEffect`: a zero-argument call of a function expression (`called`) is its
/// callee; anything else is `() => value`.
// Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
pub(crate) fn wrap_for_effect<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    called: bool,
) -> Expression<'a> {
    match value {
        Expression::CallExpression(call) if called => call.unbox().callee,
        value => concise_thunk(ast, span, value),
    }
}

/// `_$delegateEvents([...])`, appended to the module when an event is delegated.
pub fn build_delegate_events<'a>(
    ast: &AstBuilder<'a>,
    layout: &Layout<'_>,
) -> Option<Statement<'a>> {
    if layout.delegated_events.is_empty() {
        return None;
    }
    let span = Span::new(0, 0);
    let mut events = ArenaVec::with_capacity_in(layout.delegated_events.len(), ast);
    events.extend(layout.delegated_events.iter().map(|event| {
        ArrayExpressionElement::StringLiteral(StringLiteral::boxed(
            span,
            Str::from_str_in(event, ast),
            None,
            ast,
        ))
    }));
    let array = Expression::new_array_expression(span, events, ast);
    let call = call_named(ast, span, "_$delegateEvents", vec![array]);
    Some(Statement::new_expression_statement(span, call, ast))
}
