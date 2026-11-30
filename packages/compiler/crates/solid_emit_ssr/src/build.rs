//! Builds the nodes of a laid-out module: each root's value and the temps it assigns, and the
//! prelude legacy prepends (`prepend_helpers`).
//!
//! Every generated node carries the span legacy gives it, which places comments and source-map
//! segments.

use oxc_allocator::{CloneIn, GetAllocator, TakeIn, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_ast_visit::VisitMut;
use oxc_span::{GetSpan, SPAN, Span};
use oxc_str::{Ident, Str};
use oxc_syntax::node::NodeId;
use rustc_hash::{FxHashMap, FxHashSet};
use solid_kernel::Imports;
use solid_plan::{Confident, ConfidentValue, ExprRef, Fold, ObjectKey, ObjectValue, ShowTernary};

use crate::condition::{hoisted_condition_value, memo_thunk};
use crate::escape::{Escaper, Literals};
use solid_plan::SelectionValue;

use crate::{
    Attribute, AttributeForm, ChildForm, ChildValue, Init, Layout, LinkEntry, NodeLayout,
    OptionArgument, RootLayout, TemplateLayout, Value, build_component, build_spread, helper_rank,
};

/// A root's value, and the temps it assigns first (`name = init`), in order: declared before
/// its statement in a statement position, else assigned in a sequence before the value and
/// declared bare in the scope around it.
pub struct Built<'a> {
    pub value: Expression<'a>,
    pub temps: Vec<(&'a str, Expression<'a>)>,
    /// The temps of the templates lowered in place inside the root, declared bare in the scope
    /// around it (before the root's own, which a root in an expression declares there too).
    pub bare: Vec<&'a str>,
    /// The root's span, which the declarations and assignments carry.
    pub span: Span,
    /// When the root was lowered.
    pub order: usize,
}

impl<'a> Built<'a> {
    /// The value in an expression: `(a = init, …, value)`, its temps declared elsewhere.
    pub fn in_place(self, ast: &AstBuilder<'a>) -> Expression<'a> {
        sequence(ast, self.span, self.temps, self.value)
    }

    /// The temps as one `var a = init, …;` before the root's statement.
    pub fn declaration(&mut self, ast: &AstBuilder<'a>) -> Option<Statement<'a>> {
        if self.temps.is_empty() {
            return None;
        }
        let temps = std::mem::take(&mut self.temps);
        Some(var_declaration(
            ast,
            self.span,
            temps.into_iter().map(|(name, init)| (name, Some(init))),
        ))
    }
}

/// `(a = init, …, value)`, or the value alone without temps.
pub(crate) fn sequence<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    temps: Vec<(&'a str, Expression<'a>)>,
    value: Expression<'a>,
) -> Expression<'a> {
    if temps.is_empty() {
        return value;
    }
    let mut expressions = ArenaVec::with_capacity_in(temps.len() + 1, ast);
    for (name, init) in temps {
        let target = AssignmentTarget::AssignmentTargetIdentifier(IdentifierReference::boxed(
            span,
            Ident::from_str_in(name, ast),
            ast,
        ));
        expressions.push(Expression::new_assignment_expression(
            span,
            AssignmentOperator::Assign,
            target,
            init,
            ast,
        ));
    }
    expressions.push(value);
    Expression::new_sequence_expression(span, expressions, ast)
}

/// What building needs beside the layout: the module the helpers come from, the imports (for
/// `_$escape`, which escaping requests as it wraps), and the memo helper's local name.
pub struct Builder<'b, 'a> {
    pub ast: &'b AstBuilder<'a>,
    pub imports: &'b mut Imports,
    pub module_name: &'b str,
    /// `_$memo` (after the configured name); `None` when `memoWrapper` is off.
    pub memo: Option<&'b str>,
    /// The native elements escaping left as they are, by node: a template of one part there
    /// is its name alone (Babel's `wontEscape`).
    pub wont_escape: &'b mut FxHashSet<NodeId>,
    /// The lowered `<Show>` elements, by node: each is left in its ternary's consequent as it is,
    /// its children for the root `ShowBody` built where the output puts it.
    pub shows: &'b FxHashSet<NodeId>,
    /// Those that are not roots of their own: met by the escaper, each stands for its children's
    /// fragment.
    pub consequents: &'b FxHashSet<NodeId>,
    /// The `_self$` each captured `this` is written as, by node.
    pub this_names: &'b FxHashMap<NodeId, String>,
    /// Under `hoistProps`, what the output adds, for the pass after splicing.
    pub props: Option<&'b mut crate::hoist::Registry<'a>>,
}

/// What building one root reads and writes.
pub(crate) struct Cx<'c, 'a> {
    pub(crate) ast: &'c AstBuilder<'a>,
    pub(crate) sources: Sources<'a>,
    pub(crate) escaper: Escaper<'c, 'a>,
    pub(crate) memo: Option<&'c str>,
    /// Whether an `_$ssr` call was written.
    pub(crate) ssr: bool,
    pub(crate) this_names: &'c FxHashMap<NodeId, String>,
    /// When the root being built was lowered.
    pub(crate) root: usize,
    /// Under `hoistProps`: what the output adds, and each component tag's reference, by the
    /// element's node (the callee written for it is that reference).
    pub(crate) props: Option<&'c mut crate::hoist::Registry<'a>>,
    pub(crate) callees: FxHashMap<NodeId, oxc_semantic::ReferenceId>,
}

/// Builds a laid-out root, moving its hole expressions out of `root` (its JSX). `show_body`
/// builds the consequent of a lowered `<Show>`, `root` being its element.
pub fn build_node<'a>(
    builder: &mut Builder<'_, 'a>,
    layout: &RootLayout<'_>,
    root: &mut Expression<'a>,
    show_body: bool,
) -> Built<'a> {
    let ast = builder.ast;
    let span = root.span();
    let hoisting = builder.props.is_some();
    let (expressions, shows, callees) = take_sources(
        root,
        ast,
        builder.shows,
        builder.this_names,
        show_body,
        hoisting,
    );
    let mut cx = Cx {
        ast,
        sources: Sources {
            expressions,
            shows,
            copies: FxHashMap::default(),
        },
        escaper: Escaper {
            ast,
            wrapped: false,
            wont_escape: Vec::new(),
            shows: builder.consequents,
        },
        memo: builder.memo,
        ssr: false,
        this_names: builder.this_names,
        root: layout.order,
        props: builder.props.as_deref_mut(),
        callees,
    };
    let wont_escape = matches!(root, Expression::JSXElement(element)
        if builder.wont_escape.contains(&element.node_id()));
    let (value, temps) = match &layout.node {
        NodeLayout::Template(template) => build_template(&mut cx, template, wont_escape),
        NodeLayout::Spread(spread) => (build_spread::spread_element(&mut cx, spread), Vec::new()),
        NodeLayout::Component(component) => {
            (build_component::component(&mut cx, component), Vec::new())
        }
        NodeLayout::Fragment(fragment) => {
            (build_component::fragment(&mut cx, fragment), Vec::new())
        }
    };
    if cx.escaper.wrapped {
        builder.imports.request(
            helper_rank("escape"),
            builder.module_name,
            "escape",
            "_$escape",
        );
    }
    if cx.ssr {
        builder
            .imports
            .request(helper_rank("ssr"), builder.module_name, "ssr", "_$ssr");
    }
    builder.wont_escape.extend(cx.escaper.wont_escape);
    // What the builder did not take is dropped from the output, with the writes in it.
    if let Some(props) = cx.props {
        props.dropped(cx.sources.expressions.into_values());
    }
    Built {
        value,
        temps,
        bare: layout
            .bare
            .iter()
            .map(|name| Ident::from_str_in(name, ast).as_str())
            .collect(),
        span,
        order: layout.order,
    }
}

/// A root's container expressions, moved out of its JSX, by node, and the lowered `<Show>`
/// elements in it, moved out whole (their own containers but their children taken).
pub(crate) struct Sources<'a> {
    expressions: FxHashMap<NodeId, Expression<'a>>,
    shows: FxHashMap<NodeId, Expression<'a>>,
    /// Copies made before their expressions were taken, by node.
    copies: FxHashMap<NodeId, Expression<'a>>,
}

impl<'a> Sources<'a> {
    pub(crate) fn take(&mut self, value: ExprRef) -> Expression<'a> {
        self.expressions
            .remove(&value.0)
            .expect("every runtime value was taken from the root")
    }

    /// Copies `value` for a later [`copy`](Self::copy), before anything takes it.
    pub(crate) fn reserve(&mut self, value: ExprRef, ast: &AstBuilder<'a>) {
        let copy = self.expressions[&value.0].clone_in_with_semantic_ids(ast.allocator());
        self.copies.insert(value.0, copy);
    }

    pub(crate) fn copy(&mut self, value: ExprRef) -> Expression<'a> {
        self.copies.remove(&value.0).expect("a copy is reserved")
    }

    /// A lowered `<Show>` element, for its ternary's consequent.
    pub(crate) fn take_show(&mut self, show: NodeId) -> Expression<'a> {
        self.shows.remove(&show).expect("a lowered Show is taken")
    }
}

/// Moves every expression of a root's containers, spread children and spread attributes out of
/// its JSX, and the lowered `<Show>` elements in it (a root that is one too, unless its children
/// are what is built), their children left in them.
// Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
#[allow(clippy::type_complexity, clippy::wildcard_enum_match_arm)]
fn take_sources<'a>(
    root: &mut Expression<'a>,
    ast: &AstBuilder<'a>,
    lowered: &FxHashSet<NodeId>,
    this_names: &FxHashMap<NodeId, String>,
    show_body: bool,
    record_callees: bool,
) -> (
    FxHashMap<NodeId, Expression<'a>>,
    FxHashMap<NodeId, Expression<'a>>,
    FxHashMap<NodeId, oxc_semantic::ReferenceId>,
) {
    struct Take<'a, 'b> {
        ast: &'b AstBuilder<'a>,
        lowered: &'b FxHashSet<NodeId>,
        this_names: &'b FxHashMap<NodeId, String>,
        sources: FxHashMap<NodeId, Expression<'a>>,
        shows: FxHashMap<NodeId, Expression<'a>>,
        /// Each component tag's reference (its member's object's), when recorded.
        callees: Option<FxHashMap<NodeId, oxc_semantic::ReferenceId>>,
    }
    impl<'a> Take<'a, '_> {
        /// A lowered `<Show>`: its attributes' expressions, then the element itself.
        fn show(&mut self, element: &mut JSXElement<'a>) {
            self.visit_jsx_opening_element(&mut element.opening_element);
        }

        /// An expression moved out, each `this` the root's pre-pass replaces written as its
        /// capture.
        fn moved(&mut self, node: NodeId, mut expression: Expression<'a>) {
            if !self.this_names.is_empty() {
                substitute_this(self.ast, self.this_names, &mut expression);
            }
            self.sources.insert(node, expression);
        }
    }
    impl<'a> VisitMut<'a> for Take<'a, '_> {
        fn visit_jsx_element(&mut self, element: &mut JSXElement<'a>) {
            if let Some(callees) = &mut self.callees {
                let mut name = match &element.opening_element.name {
                    JSXElementName::IdentifierReference(tag) => tag.reference_id.get(),
                    JSXElementName::MemberExpression(member) => {
                        let mut object = &member.object;
                        loop {
                            match object {
                                JSXMemberExpressionObject::MemberExpression(inner) => {
                                    object = &inner.object;
                                }
                                JSXMemberExpressionObject::IdentifierReference(tag) => {
                                    break tag.reference_id.get();
                                }
                                JSXMemberExpressionObject::ThisExpression(_) => break None,
                            }
                        }
                    }
                    _ => None,
                };
                if let Some(reference) = name.take() {
                    callees.insert(element.node_id(), reference);
                }
            }
            oxc_ast_visit::walk_mut::walk_jsx_element(self, element);
        }
        fn visit_jsx_child(&mut self, child: &mut JSXChild<'a>) {
            if let JSXChild::Element(element) = child
                && !self.lowered.is_empty()
                && self.lowered.contains(&element.node_id())
            {
                self.show(element);
                let JSXChild::Element(element) = child.take_in(self.ast) else {
                    unreachable!("matched above");
                };
                let node = element.node_id();
                self.shows.insert(node, Expression::JSXElement(element));
                return;
            }
            oxc_ast_visit::walk_mut::walk_jsx_child(self, child);
        }
        fn visit_jsx_expression_container(&mut self, container: &mut JSXExpressionContainer<'a>) {
            if let Some(expression) = container.expression.as_expression() {
                let node = expression.node_id();
                let expression = container.expression.take_in(self.ast).into_expression();
                self.moved(node, expression);
            }
        }
        fn visit_jsx_spread_child(&mut self, spread: &mut JSXSpreadChild<'a>) {
            let node = spread.expression.node_id();
            let expression = spread.expression.take_in(self.ast);
            self.moved(node, expression);
        }
        fn visit_jsx_spread_attribute(&mut self, spread: &mut JSXSpreadAttribute<'a>) {
            let node = spread.argument.node_id();
            let expression = spread.argument.take_in(self.ast);
            self.moved(node, expression);
        }
    }
    let mut take = Take {
        ast,
        lowered,
        this_names,
        sources: FxHashMap::default(),
        shows: FxHashMap::default(),
        callees: record_callees.then(FxHashMap::default),
    };
    match root {
        // A root that is a lowered `<Show>` (its wrapper fragment) holds its element whole.
        Expression::JSXElement(element) if !show_body && lowered.contains(&element.node_id()) => {
            take.show(element);
            let node = element.node_id();
            let element = root.take_in(ast);
            take.shows.insert(node, element);
        }
        root => take.visit_expression(root),
    }
    (take.sources, take.shows, take.callees.unwrap_or_default())
}

/// Writes each `this` of `expression` that a capture replaces as the capture's name.
fn substitute_this<'a>(
    ast: &AstBuilder<'a>,
    names: &FxHashMap<NodeId, String>,
    expression: &mut Expression<'a>,
) {
    struct Substitute<'s, 'b, 'a> {
        ast: &'b AstBuilder<'a>,
        names: &'s FxHashMap<NodeId, String>,
    }
    impl<'a> VisitMut<'a> for Substitute<'_, '_, 'a> {
        fn visit_expression(&mut self, expression: &mut Expression<'a>) {
            if let Expression::ThisExpression(this) = expression
                && let Some(name) = self.names.get(&this.node_id())
            {
                let node = this.node_id();
                let replacement = identifier(self.ast, this.span, name);
                replacement.set_node_id(node);
                *expression = replacement;
                return;
            }
            oxc_ast_visit::walk_mut::walk_expression(self, expression);
        }
    }
    Substitute { ast, names }.visit_expression(expression);
}

/// A template lowered in place: `(a = init, …, _$ssr(...))`.
pub(crate) fn template_in_place<'a>(
    cx: &mut Cx<'_, 'a>,
    layout: &TemplateLayout<'_>,
) -> Expression<'a> {
    let (value, temps) = build_template(cx, layout, false);
    sequence(cx.ast, layout.span, temps, value)
}

/// `_$ssr(_tmpl$N, ...values)` (values only for a template of several parts), and its temps;
/// where escaping left the element as it is, a template of one part is `_tmpl$N` alone.
#[allow(clippy::type_complexity)]
fn build_template<'a>(
    cx: &mut Cx<'_, 'a>,
    layout: &TemplateLayout<'_>,
    wont_escape: bool,
) -> (Expression<'a>, Vec<(&'a str, Expression<'a>)>) {
    let ast = cx.ast;
    let span = layout.span;
    // An option's hole copies its value and `selected`, which its attributes and children
    // keep: copied before anything is taken.
    for temp in &layout.temps {
        match &temp.init {
            Init::Attribute(attribute) => reserve_copies(cx, attribute),
            Init::Group(members) => {
                for member in members {
                    match member {
                        Init::Attribute(attribute) => reserve_copies(cx, attribute),
                        Init::Child { .. } => {}
                        Init::HydrationKey
                        | Init::Ref(_)
                        | Init::Group(_)
                        | Init::Component { .. }
                        | Init::Spread { .. }
                        | Init::Select { .. } => {
                            unreachable!("only attributes and text holes group")
                        }
                    }
                }
            }
            Init::Child { .. }
            | Init::HydrationKey
            | Init::Ref(_)
            | Init::Component { .. }
            | Init::Spread { .. }
            | Init::Select { .. } => {}
        }
    }
    for value in &layout.values {
        match value {
            Value::Attribute(attribute) => reserve_copies(cx, attribute),
            Value::Temp { .. } => {}
        }
    }
    // Temps first: they are evaluated, and so their expressions taken, before the values.
    let temps = layout
        .temps
        .iter()
        .map(|temp| {
            let init = init(cx, &temp.init, span);
            (Ident::from_str_in(&temp.name, ast).as_str(), init)
        })
        .collect::<Vec<_>>();
    if wont_escape && layout.parts == 1 {
        // Legacy writes the template's name before placing its temps (a ref's), dropping them.
        drop(temps);
        return (identifier(ast, span, &layout.template), Vec::new());
    }
    cx.ssr = true;
    let mut arguments = ArenaVec::with_capacity_in(1 + layout.values.len(), ast);
    arguments.push(Argument::from(identifier(ast, span, &layout.template)));
    if layout.parts > 1 {
        for value in &layout.values {
            arguments.push(Argument::from(match value {
                Value::Temp { name, span } => identifier(ast, *span, name),
                Value::Attribute(attribute) => attribute_value(cx, attribute),
            }));
        }
    }
    (call(ast, span, "_$ssr", arguments), temps)
}

/// Copies the source expressions an option's hole reads, which its attributes and children take.
fn reserve_copies<'a>(cx: &mut Cx<'_, 'a>, attribute: &Attribute<'_>) {
    if let AttributeForm::Option { value, own, .. } = &attribute.form {
        for argument in std::iter::once(value).chain(own) {
            if let OptionArgument::Copy(value) = argument {
                cx.sources.reserve(*value, cx.ast);
            }
        }
    }
}

/// A temp's value; `span` is its template's.
pub(crate) fn init<'a>(cx: &mut Cx<'_, 'a>, temp: &Init<'_>, span: Span) -> Expression<'a> {
    let ast = cx.ast;
    match temp {
        Init::Child {
            value,
            span,
            form,
            escape,
            select,
            scope,
            fold,
        } => {
            let take = |cx: &mut Cx<'_, 'a>, value: ExprRef| {
                let value = cx.sources.take(value);
                match fold {
                    Some(object) => fold_object(ast, value, object),
                    None => value,
                }
            };
            let value = match value {
                ChildValue::Source(value) => take(cx, *value),
                ChildValue::Show(ternary) => show_ternary(cx, ternary),
                ChildValue::TextNode(value) => {
                    let value = take(cx, *value);
                    let space = string(ast, *span, " ");
                    Expression::new_logical_expression(
                        *span,
                        value,
                        LogicalOperator::Or,
                        space,
                        ast,
                    )
                }
            };
            let mut value = child_form(cx, *span, value, form);
            if *escape {
                cx.escaper.escape(&mut value, false, Literals::Top);
            }
            if let Some(select) = select {
                value = select_in(ast, *span, select, value);
            }
            if *scope {
                value = call_with(ast, *span, "_$scope", [value]);
            }
            value
        }
        Init::HydrationKey => call(ast, span, "_$ssrHydrationKey", ArenaVec::new_in(ast)),
        Init::Attribute(attribute) => {
            let value = attribute_value(cx, attribute);
            attribute_thunk(ast, attribute, value)
        }
        Init::Ref(value) => cx.sources.take(*value),
        Init::Group(members) => {
            let mut bodies = ArenaVec::with_capacity_in(members.len(), ast);
            for member in members {
                bodies.push(ArrayExpressionElement::from(match member {
                    Init::Attribute(attribute) => attribute_value(cx, attribute),
                    member @ Init::Child { .. } => unwrapped(ast, init(cx, member, span)),
                    Init::HydrationKey
                    | Init::Ref(_)
                    | Init::Group(_)
                    | Init::Component { .. }
                    | Init::Spread { .. }
                    | Init::Select { .. } => {
                        unreachable!("only attribute thunks and text holes group")
                    }
                }));
            }
            let array = Expression::new_array_expression(SPAN, bodies, ast);
            let mut arguments = ArenaVec::with_capacity_in(2, ast);
            arguments.push(Argument::from(thunk_of(ast, SPAN, array)));
            arguments.push(Argument::from(Expression::new_numeric_literal(
                SPAN,
                members.len() as f64,
                None,
                ast,
            )));
            call(ast, SPAN, "_$ssrGroup", arguments)
        }
        Init::Spread { layout, select } => {
            let value = build_spread::spread_element(cx, layout);
            match select {
                Some(select) => select_in(ast, layout.element.span, select, value),
                None => value,
            }
        }
        Init::Component {
            layout,
            escape,
            select,
        } => {
            let mut value = build_component::component(cx, layout);
            if *escape {
                cx.escaper.escape(&mut value, false, Literals::Top);
            }
            match select {
                Some(select) => select_in(ast, layout.plan.span, select, value),
                None => value,
            }
        }
        Init::Select { span, value } => {
            let value = match value {
                SelectionValue::Bare => string(ast, SPAN, ""),
                SelectionValue::Text { text, span } => string(ast, *span, text),
                SelectionValue::Expression {
                    value, confident, ..
                } => {
                    let value = cx.sources.take(*value);
                    match confident {
                        Some(confident) => folded(ast, value.span(), confident),
                        None => value,
                    }
                }
                SelectionValue::Empty => unreachable!("an empty value binds nothing"),
            };
            call_with(ast, *span, "_$ssrSelect", [value])
        }
    }
}

/// Babel's `selectScoped`: a hole rendered under a bound select's state, `_$ssrIn(_s$, () =>
/// value)`; a thunk stays one, `() => _$ssrIn(_s$, () => body)`.
// Matches on oxc's nodes fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
fn select_in<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    select: &str,
    value: Expression<'a>,
) -> Expression<'a> {
    let thunk = matches!(&value, Expression::ArrowFunctionExpression(arrow)
        if arrow.params.items.is_empty()
            && (arrow.is_expression()
                || arrow.get_function_body().is_some_and(|body| matches!(
                    body.statements.as_slice(),
                    [Statement::ReturnStatement(ret)] if ret.argument.is_some()))));
    let scoped = |body| {
        call_with(
            ast,
            span,
            "_$ssrIn",
            [identifier(ast, span, select), thunk_of(ast, span, body)],
        )
    };
    if thunk {
        thunk_of(ast, span, scoped(unwrapped(ast, value)))
    } else {
        scoped(value)
    }
}

/// Babel's `unwrapExpressionArrow`: the body of an arrow without parameters that is an
/// expression or one `return` of a value, anything else as it is.
// Matches on oxc's nodes fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
fn unwrapped<'a>(ast: &AstBuilder<'a>, value: Expression<'a>) -> Expression<'a> {
    let Expression::ArrowFunctionExpression(mut arrow) = value else {
        return value;
    };
    if arrow.params.items.is_empty() {
        if let Some(body) = arrow.get_expression_mut() {
            return body.take_in(ast);
        }
        if let Some(body) = arrow.get_function_body_mut()
            && let [Statement::ReturnStatement(ret)] = body.statements.as_mut_slice()
            && let Some(argument) = &mut ret.argument
        {
            return argument.take_in(ast);
        }
    }
    Expression::ArrowFunctionExpression(arrow)
}

/// A child hole's value as its form writes it.
fn child_form<'a>(
    cx: &mut Cx<'_, 'a>,
    span: Span,
    value: Expression<'a>,
    form: &ChildForm<'_>,
) -> Expression<'a> {
    let ast = cx.ast;
    match form {
        ChildForm::Raw => value,
        ChildForm::Thunk => thunk_of(ast, span, value),
        ChildForm::Condition { condition, memo } => {
            let mut hoisted = None;
            let value = hoisted_condition_value(
                ast,
                span,
                value,
                condition,
                memo.as_deref(),
                cx.memo,
                &mut hoisted,
            );
            let thunk = thunk_of(ast, span, value);
            match hoisted {
                // `(() => { var _c$ = memo(() => test); return () => value; })()`.
                Some((name, test)) => {
                    let init = memo_thunk(ast, span, test, cx.memo);
                    let declaration = var_declaration(
                        ast,
                        span,
                        [(Ident::from_str_in(name, ast).as_str(), Some(init))],
                    );
                    let mut statements = ArenaVec::with_capacity_in(2, ast);
                    statements.push(declaration);
                    statements.push(Statement::new_return_statement(span, Some(thunk), ast));
                    let body = FunctionBody::boxed(span, ArenaVec::new_in(ast), statements, ast);
                    let arrow = arrow(
                        ast,
                        span,
                        ArenaVec::new_in(ast),
                        ArrowFunctionBody::FunctionBody(body),
                    );
                    call_expression(ast, span, arrow, ArenaVec::new_in(ast))
                }
                None => thunk,
            }
        }
    }
}

/// A lowered `<Show>`'s ternary, `when ? consequent : fallback` (`void 0` for a missing part),
/// every generated node spanned like the element; the consequent is the element itself, left
/// for the root `ShowBody` to be built where the output puts it.
// Matches on oxc's `Expression` fall back for every other shape; the lint is for plan enums.
#[allow(clippy::wildcard_enum_match_arm)]
pub(crate) fn show_ternary<'a>(cx: &mut Cx<'_, 'a>, ternary: &ShowTernary) -> Expression<'a> {
    let ast = cx.ast;
    let span = ternary.span;
    let void = || {
        let zero = Expression::new_numeric_literal(span, 0.0, None, ast);
        Expression::new_unary_expression(span, UnaryOperator::Void, zero, ast)
    };
    let test = cx.sources.take(ternary.when);
    let consequent = match (ternary.body, &ternary.callback) {
        // A callback's body, each `u()` a copy of `when`, for the root `ShowCallbackBody`.
        (Some(_), Some(callback)) => {
            let Expression::ArrowFunctionExpression(arrow) =
                without_wrappers(cx.sources.take(callback.callback))
            else {
                unreachable!("planned as an arrow");
            };
            let mut body = match arrow.unbox().body {
                ArrowFunctionBody::FunctionBody(_) => unreachable!("planned with a JSX body"),
                body => without_wrappers(body.into_expression()),
            };
            substitute_calls(ast, &test, callback, &mut body);
            body
        }
        (Some(_), None) => cx.sources.take_show(ternary.show),
        (None, _) => void(),
    };
    let alternate = match ternary.fallback {
        Some(fallback) => cx.sources.take(fallback),
        None => void(),
    };
    Expression::new_conditional_expression(span, test, consequent, alternate, ast)
}

/// Replaces each of the callback's `u()` calls in `expression` by a copy of `when`, which keeps
/// the call's node (the plan's references to it hold), and each bare read by
/// `() => { return when; }`.
fn substitute_calls<'a>(
    ast: &AstBuilder<'a>,
    when: &Expression<'a>,
    callback: &solid_plan::ShowCallbackBody,
    expression: &mut Expression<'a>,
) {
    struct Substitute<'s, 'b, 'a> {
        ast: &'b AstBuilder<'a>,
        when: &'s Expression<'a>,
        calls: &'s [NodeId],
        bare: &'s [NodeId],
    }
    impl<'a> VisitMut<'a> for Substitute<'_, '_, 'a> {
        fn visit_expression(&mut self, expression: &mut Expression<'a>) {
            if let Expression::CallExpression(call) = expression
                && self.calls.contains(&call.node_id())
            {
                // A copy keeps the references: `hoistProps` reads what it closes over.
                let copy = self.when.clone_in_with_semantic_ids(self.ast.allocator());
                copy.set_node_id(call.node_id());
                *expression = copy;
                return;
            }
            if let Expression::Identifier(read) = expression
                && self.bare.contains(&read.node_id())
            {
                let copy = self.when.clone_in_with_semantic_ids(self.ast.allocator());
                let arrow = thunk_of(self.ast, read.span, copy);
                arrow.set_node_id(read.node_id());
                *expression = arrow;
                return;
            }
            oxc_ast_visit::walk_mut::walk_expression(self, expression);
        }
    }
    Substitute {
        ast,
        when,
        calls: &callback.calls,
        bare: &callback.bare,
    }
    .visit_expression(expression);
}

/// An expression through parentheses and the TypeScript wrappers a `<Show>` callback may
/// carry.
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

/// `callee(...arguments)`.
pub(crate) fn call_expression<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: Expression<'a>,
    arguments: ArenaVec<'a, Argument<'a>>,
) -> Expression<'a> {
    Expression::new_call_expression(span, callee, None, arguments, false, ast)
}

/// An attribute's value as written in place (or as a thunk's body).
fn attribute_value<'a>(cx: &mut Cx<'_, 'a>, attribute: &Attribute<'_>) -> Expression<'a> {
    let ast = cx.ast;
    let span = attribute.span;
    match &attribute.form {
        AttributeForm::Escaped {
            name,
            value,
            object,
        } => {
            let mut value = cx.sources.take(*value);
            if let Some(object) = object {
                value = fold_object(ast, value, object);
            }
            let mut value = link_assignment(ast, span, attribute.link.as_deref(), value);
            cx.escaper.escape(&mut value, true, Literals::Top);
            call_with(
                ast,
                span,
                "_$ssrAttribute",
                [string(ast, span, name), value],
            )
        }
        AttributeForm::Nullable {
            class,
            parameter,
            value,
        } => {
            let value = cx.sources.take(*value);
            let (key, serializer) = if *class {
                ("class", "_$ssrClassName")
            } else {
                ("style", "_$ssrStyle")
            };
            let serialized = call_with(ast, span, serializer, [identifier(ast, span, parameter)]);
            let attribute = call_with(
                ast,
                span,
                "_$ssrAttribute",
                [string(ast, span, key), serialized],
            );
            let test = Expression::new_binary_expression(
                span,
                identifier(ast, span, parameter),
                BinaryOperator::Equality,
                Expression::new_null_literal(span, ast),
                ast,
            );
            let body = Expression::new_conditional_expression(
                span,
                test,
                string(ast, span, ""),
                attribute,
                ast,
            );
            let arrow = concise_arrow(ast, span, parameter, body);
            Expression::new_call_expression(
                span,
                arrow,
                None,
                ArenaVec::from_value_in(Argument::from(value), ast),
                false,
                ast,
            )
        }
        AttributeForm::Quoted(value) => {
            let value = cx.sources.take(*value);
            // A link attribute's template literal is escaped whole, as the value it assigns.
            let mut value = link_assignment(ast, span, attribute.link.as_deref(), value);
            cx.escaper.escape(&mut value, true, Literals::Top);
            value
        }
        AttributeForm::Option { value, select, own } => {
            let mut argument = |argument: &OptionArgument| match argument {
                OptionArgument::Text(text) => string(ast, span, text),
                OptionArgument::One => Expression::new_numeric_literal(span, 1.0, None, ast),
                OptionArgument::Copy(value) => cx.sources.copy(*value),
            };
            let mut arguments = ArenaVec::with_capacity_in(3, ast);
            arguments.push(Argument::from(argument(value)));
            if select.is_some() || own.is_some() {
                let state = select.as_deref().unwrap_or("undefined");
                arguments.push(Argument::from(identifier(ast, span, state)));
            }
            if let Some(own) = own {
                arguments.push(Argument::from(argument(own)));
            }
            call(ast, span, "_$ssrOption", arguments)
        }
        AttributeForm::LinkClaim { hoisted, entries } => {
            let object = match hoisted {
                Some(name) => identifier(ast, span, name),
                None => Expression::new_object_expression(
                    span,
                    ArenaVec::from_iter_in(
                        entries.iter().map(|(key, entry)| {
                            let value = match entry {
                                LinkEntry::Static(text) => string(ast, span, text),
                                LinkEntry::Temp(temp) => identifier(ast, span, temp),
                            };
                            build_component::property(ast, span, key, value)
                        }),
                        ast,
                    ),
                    ast,
                ),
            };
            call_with(ast, span, "_$ssrLinkClaim", [object])
        }
        AttributeForm::StyleSpread { value, object } => {
            let value = fold_object(ast, cx.sources.take(*value), object);
            call_with(ast, span, "_$ssrStyle", [value])
        }
        AttributeForm::ClassSpread { value, object } => {
            let value = fold_object(ast, cx.sources.take(*value), object);
            call_with(ast, span, "_$ssrClassName", [value])
        }
        AttributeForm::StyleObject { value, object } => {
            let value = fold_object(ast, cx.sources.take(*value), object);
            style_properties(ast, span, value, object, &mut cx.escaper)
        }
        AttributeForm::ClassObject { value, object } => {
            let value = fold_object(ast, cx.sources.take(*value), object);
            class_object(ast, span, value, object, &mut cx.escaper)
        }
    }
}

/// `temp = value` for a link-claim anchor's link attribute, its value as it is otherwise.
fn link_assignment<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    temp: Option<&str>,
    value: Expression<'a>,
) -> Expression<'a> {
    match temp {
        Some(temp) => Expression::new_assignment_expression(
            span,
            AssignmentOperator::Assign,
            AssignmentTarget::AssignmentTargetIdentifier(IdentifierReference::boxed(
                span,
                Ident::from_str_in(temp, ast),
                ast,
            )),
            value,
            ast,
        ),
        None => value,
    }
}

/// A dynamic attribute's thunk: `() => { return v; }`, or for a quoted value Babel's
/// `inlineCallExpression` (the plain callee of a zero-argument call).
fn attribute_thunk<'a>(
    ast: &AstBuilder<'a>,
    attribute: &Attribute<'_>,
    value: Expression<'a>,
) -> Expression<'a> {
    if attribute.form.quoted() {
        let span = value.span();
        if let Expression::CallExpression(call) = &value
            && call.arguments.is_empty()
            && is_plain_callee(&call.callee)
            && let Expression::CallExpression(call) = value
        {
            return call.unbox().callee;
        }
        return thunk_of(ast, span, value);
    }
    thunk_of(ast, attribute.span, value)
}

fn is_plain_callee(callee: &Expression<'_>) -> bool {
    !matches!(
        callee,
        Expression::CallExpression(_)
            | Expression::StaticMemberExpression(_)
            | Expression::ComputedMemberExpression(_)
            | Expression::PrivateFieldExpression(_)
    )
}

/// `_$ssrStyleProperty("k:", v)` for one property, `_$ssrStyleProperties("k:", v, …)` for
/// several: static keys escaped now, computed ones at runtime, values escaped as attribute text.
fn style_properties<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    object: &ObjectValue,
    escaper: &mut Escaper<'_, 'a>,
) -> Expression<'a> {
    let Expression::ObjectExpression(literal) = value else {
        unreachable!("planned as an object");
    };
    let mut arguments = ArenaVec::with_capacity_in(object.properties.len() * 2, ast);
    for (planned, property) in object.properties.iter().zip(literal.unbox().properties) {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            unreachable!("a spread object is written whole");
        };
        let property = property.unbox();
        let key = match &planned.key {
            ObjectKey::Static { name, .. } => string(
                ast,
                span,
                &format!("{}:", solid_html::escape_attribute(name)),
            ),
            ObjectKey::Computed { .. } => {
                let key = property.key.into_expression();
                let key = escaper.call(key, true);
                // `_$escape(key, true) + ":"`, spanned like the attribute.
                let key = rewrap(key, span);
                Expression::new_binary_expression(
                    span,
                    key,
                    BinaryOperator::Addition,
                    string(ast, span, ":"),
                    ast,
                )
            }
            ObjectKey::Unnamed { .. } | ObjectKey::Spread => {
                unreachable!("refused when laid out")
            }
        };
        let mut value = property.value;
        escaper.escape(&mut value, true, Literals::Escape);
        arguments.push(Argument::from(key));
        arguments.push(Argument::from(value));
    }
    let helper = if object.properties.len() == 1 {
        "_$ssrStyleProperty"
    } else {
        "_$ssrStyleProperties"
    };
    call(ast, span, helper, arguments)
}

/// Babel's `transformClasslistObject`: a static true key joins the text, a false one drops, any
/// other value is `value ? "key" : ""` (a computed key escaped at runtime); the result is a
/// string, the one value, or a template literal of them.
fn class_object<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
    object: &ObjectValue,
    escaper: &mut Escaper<'_, 'a>,
) -> Expression<'a> {
    let Expression::ObjectExpression(literal) = value else {
        unreachable!("planned as an object");
    };
    let total = object.properties.len();
    let mut values: Vec<Expression<'a>> = Vec::new();
    let mut quasis = vec![String::new()];
    let spacer = |last: bool| if last { String::new() } else { " ".to_owned() };
    for (index, (planned, property)) in object
        .properties
        .iter()
        .zip(literal.unbox().properties)
        .enumerate()
    {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            unreachable!("a spread object is written whole");
        };
        let property = property.unbox();
        let last = index == total - 1;
        let pspan = property.span;
        let key = match &planned.key {
            ObjectKey::Static { name, quoted: true } => Some(solid_html::escape_attribute(name)),
            ObjectKey::Static {
                name,
                quoted: false,
            } => Some(name.clone()),
            ObjectKey::Computed { .. } => None,
            ObjectKey::Unnamed { .. } | ObjectKey::Spread => unreachable!("refused when laid out"),
        };
        let runtime_key = |escaper: &mut Escaper<'_, 'a>, property_key: PropertyKey<'a>| {
            rewrap(escaper.call(property_key.into_expression(), true), pspan)
        };
        if let Some(ConfidentValue::Bool(flag)) = planned.evaluated {
            if !flag {
                continue;
            }
            match key {
                Some(key) => {
                    let text = quasis.last_mut().expect("never empty");
                    if index > 0 {
                        text.push(' ');
                    }
                    text.push_str(&key);
                    if !last {
                        text.push(' ');
                    }
                }
                None => {
                    values.push(runtime_key(escaper, property.key));
                    quasis.push(spacer(last));
                }
            }
            continue;
        }
        let key = match key {
            Some(key) => string(ast, pspan, &key),
            None => runtime_key(escaper, property.key),
        };
        values.push(Expression::new_conditional_expression(
            pspan,
            property.value,
            key,
            string(ast, pspan, ""),
            ast,
        ));
        quasis.push(spacer(last));
    }
    if values.is_empty() {
        return string(ast, span, &quasis[0]);
    }
    if values.len() == 1 && quasis[0].is_empty() && quasis[1].is_empty() {
        return values.pop().expect("one value");
    }
    template_literal(ast, span, quasis, values)
}

/// A template literal of these static parts (unspanned) and values.
fn template_literal<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    quasis: Vec<String>,
    values: Vec<Expression<'a>>,
) -> Expression<'a> {
    let count = quasis.len();
    let quasis = ArenaVec::from_iter_in(
        quasis.into_iter().enumerate().map(|(index, cooked)| {
            let raw = cooked
                .replace('\\', "\\\\")
                .replace('`', "\\`")
                .replace("${", "\\${");
            TemplateElement::new(
                SPAN,
                TemplateElementValue {
                    raw: Str::from_str_in(&raw, ast),
                    cooked: Some(Str::from_str_in(&cooked, ast).into()),
                },
                index == count - 1,
                ast,
            )
        }),
        ast,
    );
    Expression::new_template_literal(span, quasis, ArenaVec::from_iter_in(values, ast), ast)
}

/// An object attribute value with the confident values Babel folds replaced by their literals.
fn fold_object<'a>(
    ast: &AstBuilder<'a>,
    value: Expression<'a>,
    object: &ObjectValue,
) -> Expression<'a> {
    if !object.folds() {
        return value;
    }
    let folds: Vec<(u32, Fold)> = object
        .properties
        .iter()
        .enumerate()
        .filter_map(|(index, property)| Some((index as u32, property.fold.clone()?)))
        .collect();
    apply_fold(ast, value, &Fold::Object(folds))
}

fn apply_fold<'a>(ast: &AstBuilder<'a>, mut value: Expression<'a>, fold: &Fold) -> Expression<'a> {
    match fold {
        Fold::Literal(literal) => folded(ast, value.span(), literal),
        Fold::Object(folds) => {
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

/// `escape(...)` re-spanned (its callee and its `true`): a key escaped at runtime carries the
/// span of what it is written for, not of the key.
fn rewrap(mut call: Expression<'_>, span: Span) -> Expression<'_> {
    if let Expression::CallExpression(escape) = &mut call {
        escape.span = span;
        if let Expression::Identifier(callee) = &mut escape.callee {
            callee.span = span;
        }
        if let Some(Argument::BooleanLiteral(flag)) = escape.arguments.get_mut(1) {
            flag.span = span;
        }
    }
    call
}

/// `() => { return value; }`, every node spanned `span`.
pub(crate) fn thunk_of<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    value: Expression<'a>,
) -> Expression<'a> {
    let statements =
        ArenaVec::from_value_in(Statement::new_return_statement(span, Some(value), ast), ast);
    let body = FunctionBody::boxed(span, ArenaVec::new_in(ast), statements, ast);
    arrow(
        ast,
        span,
        ArenaVec::new_in(ast),
        ArrowFunctionBody::FunctionBody(body),
    )
}

/// `(parameter) => body`, every node spanned `span`.
fn concise_arrow<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    parameter: &str,
    body: Expression<'a>,
) -> Expression<'a> {
    let parameter = FormalParameter::new(
        span,
        ArenaVec::new_in(ast),
        BindingPattern::new_binding_identifier(span, Ident::from_str_in(parameter, ast), ast),
        None,
        None,
        false,
        None,
        false,
        false,
        ast,
    );
    arrow(
        ast,
        span,
        ArenaVec::from_value_in(parameter, ast),
        ArrowFunctionBody::from(body),
    )
}

pub(crate) fn arrow<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    parameters: ArenaVec<'a, FormalParameter<'a>>,
    body: ArrowFunctionBody<'a>,
) -> Expression<'a> {
    let params = FormalParameters::boxed(
        span,
        FormalParameterKind::ArrowFormalParameters,
        parameters,
        None,
        ast,
    );
    Expression::new_arrow_function_expression(span, false, None, params, None, body, ast)
}

pub(crate) fn call<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: &str,
    arguments: ArenaVec<'a, Argument<'a>>,
) -> Expression<'a> {
    Expression::new_call_expression(
        span,
        identifier(ast, span, callee),
        None,
        arguments,
        false,
        ast,
    )
}

pub(crate) fn call_with<'a, const N: usize>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: &str,
    arguments: [Expression<'a>; N],
) -> Expression<'a> {
    call(
        ast,
        span,
        callee,
        ArenaVec::from_iter_in(arguments.into_iter().map(Argument::from), ast),
    )
}

pub(crate) fn identifier<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Expression<'a> {
    Expression::new_identifier(span, Ident::from_str_in(name, ast), ast)
}

pub(crate) fn string<'a>(ast: &AstBuilder<'a>, span: Span, value: &str) -> Expression<'a> {
    Expression::new_string_literal(span, Str::from_str_in(value, ast), None, ast)
}

fn declarator<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    name: &str,
    init: Option<Expression<'a>>,
) -> VariableDeclarator<'a> {
    VariableDeclarator::new(
        span,
        BindingPattern::new_binding_identifier(span, Ident::from_str_in(name, ast), ast),
        None,
        init,
        false,
        ast,
    )
}

/// `var a = init, b = init;` (or `var a, b;` without initializers), spanned `span`.
pub fn var_declaration<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    declarators: impl IntoIterator<Item = (&'a str, Option<Expression<'a>>)>,
) -> Statement<'a> {
    let declarators = ArenaVec::from_iter_in(
        declarators
            .into_iter()
            .map(|(name, init)| declarator(ast, span, name, init)),
        ast,
    );
    Statement::VariableDeclaration(VariableDeclaration::boxed(
        span,
        VariableDeclarationKind::Var,
        declarators,
        false,
        ast,
    ))
}

/// `const name = this;` (Babel's `transformThis`), every node spanned `span`.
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

/// `(() => { ...statements; return value; })()`, every node spanned `span`.
pub fn iife<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    mut statements: Vec<Statement<'a>>,
    value: Expression<'a>,
) -> Expression<'a> {
    statements.push(Statement::new_return_statement(span, Some(value), ast));
    let body = FunctionBody::boxed(
        span,
        ArenaVec::new_in(ast),
        ArenaVec::from_iter_in(statements, ast),
        ast,
    );
    let arrow = arrow(
        ast,
        span,
        ArenaVec::new_in(ast),
        ArrowFunctionBody::FunctionBody(body),
    );
    call_expression(ast, span, arrow, ArenaVec::new_in(ast))
}

/// `var a, b;`: the temps a scope declares bare, in the order they were pushed (Babel's
/// `Scope.push`, one declaration per scope); `None` without any.
pub fn bare_vars<'a>(ast: &AstBuilder<'a>, names: &[&str]) -> Option<Statement<'a>> {
    if names.is_empty() {
        return None;
    }
    let names: Vec<&'a str> = names
        .iter()
        .map(|name| Ident::from_str_in(name, ast).as_str())
        .collect();
    Some(var_declaration(
        ast,
        SPAN,
        names.into_iter().map(|name| (name, None)),
    ))
}

/// The helper imports, the program's bare temps, the template declarations, then the shapes
/// `hoistProps` made: legacy's prelude (`prepend_helpers`).
pub fn build_prelude<'a>(
    ast: &AstBuilder<'a>,
    imports: &Imports,
    layout: &Layout,
    program_vars: &[&str],
    shapes: Vec<Statement<'a>>,
) -> Vec<Statement<'a>> {
    let span = SPAN;
    let mut statements = Vec::with_capacity(layout.prelude.templates.len() + shapes.len() + 4);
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
    statements.extend(bare_vars(ast, program_vars));
    for template in &layout.prelude.templates {
        // One part is a string, several an array of strings.
        let init = match template.parts.as_slice() {
            [part] => string(ast, span, part),
            parts => Expression::new_array_expression(
                span,
                ArenaVec::from_iter_in(
                    parts
                        .iter()
                        .map(|part| ArrayExpressionElement::from(string(ast, span, part))),
                    ast,
                ),
                ast,
            ),
        };
        let name = Ident::from_str_in(&template.name, ast).as_str();
        statements.push(var_declaration(ast, span, [(name, Some(init))]));
    }
    for (name, entries) in &layout.prelude.link_objects {
        let object = Expression::new_object_expression(
            span,
            ArenaVec::from_iter_in(
                entries.iter().map(|(key, value)| {
                    build_component::property(ast, span, key, string(ast, span, value))
                }),
                ast,
            ),
            ast,
        );
        let name = Ident::from_str_in(name, ast).as_str();
        statements.push(var_declaration(ast, span, [(name, Some(object))]));
    }
    for (name, keys) in &layout.prelude.skips {
        // `k => k === "a" || k === "b"`.
        let test = keys
            .iter()
            .map(|key| {
                Expression::new_binary_expression(
                    span,
                    identifier(ast, span, "k"),
                    BinaryOperator::StrictEquality,
                    string(ast, span, key),
                    ast,
                )
            })
            .reduce(|left, right| {
                Expression::new_logical_expression(span, left, LogicalOperator::Or, right, ast)
            })
            .expect("a skip has a key");
        let predicate = concise_arrow(ast, span, "k", test);
        let name = Ident::from_str_in(name, ast).as_str();
        statements.push(var_declaration(ast, span, [(name, Some(predicate))]));
    }
    statements.extend(shapes);
    statements
}
