//! Builds the plans of a module's JSX roots.
//!
//! Implemented: native elements (static and runtime attributes, object values, spreads, text,
//! holes, nested elements), components (`component.rs`), fragments and lowered `<Show>`s
//! (`show.rs`), at every site legacy lowers a root at, and the roots nested in their
//! expressions (planned where they are; `order.rs` decides when they are lowered). Everything
//! else (the root's `this`, a `<Show>` callback, coverage pragmas, JSX in refs, in object
//! values and in classes inside a root, positions the legacy transform reaches out of source
//! order) is [`Unsupported`].

use std::cell::Cell;

use oxc_ast::ast::*;
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use oxc_span::Span;
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashMap;
use solid_semantic::static_value::{Resolve, StaticValue, Unbound, static_jsx_expression};
use solid_semantic::{BuiltinShadowing, Dynamic, Facts, JsxFacts, StaticValues, Visible};
use solid_syntax::Module;

use crate::confident::{ConfidentValue, evaluate_confident};
use crate::text::{decode_jsx_attribute_entities, trim_jsx_text};
use crate::{
    AttrSlot, BoundHandler, ChildrenAttribute, ChildrenSource, ClassArray, Condition, Confident,
    Element, ElementFlags, ExprRef, Fold, Handler, Hole, InlineValue, Insert, InsertKind,
    ObjectKey, ObjectProperty, ObjectValue, OptionValue, PlanExpr, PlanNode, PlanOptions, Plans,
    RefKind, RefShape, RemovedAttribute, Root, RootKey, RootSite, Selection, SelectionValue,
    Spread, SpreadEntry, SpreadForm, SpreadValue, Unsupported, WriteKind,
};

/// How a condition reads its branches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Branches {
    /// As written: JSX counts as dynamic.
    Source,
    /// As the universal transform has them when it decides a child hole's condition: their
    /// JSX already lowered (an element or component to a call, a fragment to its value).
    Lowered,
}

/// The plans of every JSX root of `module`, or the first construct outside what is implemented.
/// Reads `Facts::static_values` and `Facts::jsx`.
pub fn build(
    module: &Module<'_>,
    facts: &Facts,
    options: &PlanOptions<'_>,
) -> Result<Plans, Unsupported> {
    let mut builder = Builder {
        values: facts.static_values(),
        jsx: facts.jsx(),
        shadowing: facts.builtin_shadowing(),
        shows: options.lower_show.map(|_| facts.show()),
        options,
        source: module.source(),
        sites: FxHashMap::default(),
        plans: Plans {
            coverage: crate::Coverage::of(&module.program, module.source()),
            ..Plans::default()
        },
        stack: Vec::new(),
        stack_functions: Vec::new(),
        functions: 0,
        class_arrow_fragments: Default::default(),
        class_field_root: false,
        program: &module.program,
        foreign_raw_text: std::cell::OnceCell::new(),
        module_blocks: Vec::new(),
        module_item: false,
        error: None,
    };
    builder.visit_program(&module.program);
    match builder.error {
        Some(error) => Err(error),
        None => Ok(builder.plans),
    }
}

pub(crate) struct Builder<'f, 'm> {
    values: &'f StaticValues,
    pub(crate) jsx: &'f JsxFacts,
    pub(crate) shadowing: &'f BuiltinShadowing,
    /// The `<Show>` elements `lowerShow` rewrites, when it is on.
    pub(crate) shows: Option<&'f solid_semantic::ShowFacts>,
    pub(crate) options: &'f PlanOptions<'f>,
    pub(crate) source: &'m str,
    /// Roots in statement positions, found before their statement is walked.
    sites: FxHashMap<NodeId, RootSite>,
    pub(crate) plans: Plans,
    /// The roots whose expressions are being walked, innermost last, each with how many
    /// non-arrow functions were open when its walk began.
    stack: Vec<RootKey>,
    stack_functions: Vec<u32>,
    /// How many non-arrow functions the walk is inside.
    functions: u32,
    /// The fragment bodies of class property arrows.
    class_arrow_fragments: rustc_hash::FxHashSet<NodeId>,
    /// A class property's value was a root.
    class_field_root: bool,
    program: &'m Program<'m>,
    /// The `<script>`/`<style>` elements in SVG or MathML content, found when the first of
    /// those tags is planned.
    foreign_raw_text: std::cell::OnceCell<rustc_hash::FxHashSet<NodeId>>,
    /// The statement lists of the TypeScript module blocks being walked, innermost last.
    module_blocks: Vec<*const ()>,
    /// The next statement walked is an item of the program's or a module block's list.
    module_item: bool,
    error: Option<Unsupported>,
}

impl Builder<'_, '_> {
    fn fail(&mut self, error: Unsupported) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    /// Marks the roots of a statement that the transform lowers with their setup hoisted.
    fn note_statement_sites(&mut self, statement: &Statement<'_>) {
        let declaration = match statement {
            Statement::VariableDeclaration(declaration) => Some(declaration),
            Statement::ExportDeclaration(export) => match &export.declaration {
                Declaration::VariableDeclaration(declaration) => Some(declaration),
                _ => None,
            },
            Statement::ReturnStatement(statement) => {
                if let Some(Expression::JSXElement(element)) = &statement.argument {
                    self.sites.insert(
                        element.node_id(),
                        RootSite::Return {
                            statement: statement.node_id(),
                        },
                    );
                }
                if let Some(Expression::JSXFragment(fragment)) = &statement.argument {
                    self.sites.insert(
                        fragment.node_id(),
                        RootSite::Return {
                            statement: statement.node_id(),
                        },
                    );
                }
                None
            }
            _ => None,
        };
        let Some(declaration) = declaration else {
            return;
        };
        // The transform takes this path when any initializer is JSX under TypeScript
        // wrappers; only the bare ones are lowered with hoisted setup.
        let any_jsx = declaration.declarations.iter().any(|declarator| {
            declarator.init.as_ref().is_some_and(|init| {
                matches!(
                    init.get_inner_expression(),
                    Expression::JSXElement(_) | Expression::JSXFragment(_)
                )
            })
        });
        if !any_jsx {
            return;
        }
        let bare = |init: &Expression<'_>| {
            matches!(init, Expression::JSXElement(_) | Expression::JSXFragment(_))
        };
        if self.plans.wrapped_beside_bare.is_none()
            && declaration
                .declarations
                .iter()
                .any(|declarator| declarator.init.as_ref().is_some_and(bare))
            && let Some(wrapped) = declaration.declarations.iter().find_map(|declarator| {
                declarator.init.as_ref().filter(|init| {
                    !bare(init)
                        && matches!(
                            init.get_inner_expression(),
                            Expression::JSXElement(_) | Expression::JSXFragment(_)
                        )
                })
            })
        {
            self.plans.wrapped_beside_bare = Some(wrapped.span());
        }
        // The transform walks only the initializers; JSX in a pattern waits for the deferred
        // walk, out of source order.
        if declaration
            .declarations
            .iter()
            .any(|declarator| contains_jsx(|find| find.visit_binding_pattern(&declarator.id)))
        {
            return self.fail(Unsupported::new(
                declaration.span,
                "JSX in a declaration pattern",
            ));
        }
        if declaration
            .declarations
            .iter()
            .filter(|declarator| declarator.init.as_ref().is_some_and(bare))
            .nth(1)
            .is_some()
        {
            self.plans.lowered_after_error = true;
        }
        for (index, declarator) in declaration.declarations.iter().enumerate() {
            let node = match &declarator.init {
                Some(Expression::JSXElement(element)) => element.node_id(),
                Some(Expression::JSXFragment(fragment)) => fragment.node_id(),
                _ => continue,
            };
            let function_follows = declaration.declarations[index + 1..]
                .iter()
                .any(|later| holds_function_body(|find| find.visit_variable_declarator(later)));
            let mut jsx_beside = false;
            let mut elements_beside = false;
            for (other, declarator) in declaration.declarations.iter().enumerate() {
                if other == index {
                    continue;
                }
                // A bare native element is a statement root of its own (the roots nested in it
                // are its own); a component's output is the statement's.
                if let Some(Expression::JSXElement(element)) = &declarator.init
                    && !crate::component::is_component_tag(&element.opening_element.name)
                {
                    elements_beside = true;
                } else {
                    jsx_beside |= contains_jsx(|find| find.visit_variable_declarator(declarator));
                }
            }
            self.sites.insert(
                node,
                RootSite::VarInit {
                    statement: declaration.node_id(),
                    declarator: index,
                    function_follows,
                    jsx_beside,
                    elements_beside,
                },
            );
        }
    }

    fn root(&mut self, node: NodeId, span: Span, plan: Result<PlanNode, Unsupported>) {
        let site = self.sites.remove(&node).unwrap_or(RootSite::Expression);
        self.register(RootKey::Jsx(node), node, span, plan, site);
    }

    fn register(
        &mut self,
        key: RootKey,
        jsx: NodeId,
        span: Span,
        plan: Result<PlanNode, Unsupported>,
        site: RootSite,
    ) {
        match plan {
            Ok(plan) => {
                if self.options.dom_elements.is_some() {
                    foreign_elements(&plan, &mut self.plans.foreign);
                }
                let parent = self.stack.last().copied();
                let this_owner = match parent {
                    Some(parent) if !self.owns_this() => self.plans.roots[&parent].this_owner,
                    _ => key,
                };
                match parent {
                    Some(parent) => self
                        .plans
                        .roots
                        .get_mut(&parent)
                        .expect("a parent is planned first")
                        .nested
                        .push(key),
                    None => self.plans.top_level.push(key),
                }
                self.plans.roots.insert(
                    key,
                    Root {
                        key,
                        span,
                        jsx,
                        node: plan,
                        site,
                        this_owner,
                        nested: Vec::new(),
                        parent,
                    },
                );
            }
            Err(error) => self.fail(error),
        }
    }

    /// The plan of a root that is an element: a lowered `<Show>`'s wrapper fragment, or the
    /// element. A nested root's own `this` tag is captured with its parent's.
    pub(crate) fn root_plan(&self, element: &JSXElement<'_>) -> Result<PlanNode, Unsupported> {
        match self.lowered_show(element) {
            Some(lowering) if lowering.form == solid_semantic::ShowForm::Expression => {
                self.show_wrapper(element, lowering).map(PlanNode::Fragment)
            }
            Some(_) => Err(Unsupported::new(
                element.span,
                "Show in an unexpected position",
            )),
            // The root's own `this` tag stays when the root replaces its own `this`.
            None => self.node(element, self.owns_this(), false),
        }
    }

    /// Plans the roots nested in the expressions of the root `key` (an element's or fragment's
    /// attributes and children, through its inline elements and fragments).
    fn nested_roots(&mut self, key: RootKey, visit: impl FnOnce(&mut Self)) {
        if self.error.is_none() && self.plans.roots.contains_key(&key) {
            self.stack.push(key);
            self.stack_functions.push(self.functions);
            visit(self);
            self.stack_functions.pop();
            self.stack.pop();
        }
    }

    /// Whether a root met now replaces its own `this` (Babel's `transformThis` runs on it with
    /// nothing replaced yet): it has no parent, or a non-arrow function stands between them.
    pub(crate) fn owns_this(&self) -> bool {
        self.stack_functions
            .last()
            .is_none_or(|&functions| self.functions > functions)
    }

    /// Records the `this` sites a root that owns its `this` replaces.
    fn this_sites(&mut self, key: RootKey, visit: impl FnOnce(&mut ThisSites<'_>)) {
        let Some(root) = self.plans.roots.get(&key) else {
            return;
        };
        // Most roots never spell `this`.
        if self.error.is_some()
            || root.this_owner != key
            || !may_contain(self.source, root.span, "this")
        {
            return;
        }
        let mut sites = ThisSites {
            root: key,
            element: match key {
                RootKey::Jsx(node) => Some(node),
                RootKey::ShowBody { .. } | RootKey::ShowCallbackBody { .. } => None,
            },
            sites: &mut self.plans.this_sites,
            found: false,
        };
        visit(&mut sites);
        if sites.found {
            // Legacy replaces this body's `this` while the class field is read, with no function
            // around, and never declares the capture.
            if let RootKey::Jsx(node) = key
                && self.class_arrow_fragments.contains(&node)
            {
                let span = self.plans.roots[&key].span;
                return self.fail(Unsupported::new(span, "this in a fragment class arrow"));
            }
            self.plans.this_capturers.insert(key);
        }
    }

    fn element_expressions<'a>(&mut self, element: &JSXElement<'a>) {
        let children = self.lowered_show(element).map(|lowering| lowering.children);
        let show_body = children == Some(solid_semantic::ShowChildren::Jsx);
        for attribute in &element.opening_element.attributes {
            match attribute {
                JSXAttributeItem::Attribute(attribute) => match &attribute.value {
                    Some(JSXAttributeValue::ExpressionContainer(container)) => {
                        if let Some(expression) = container.expression.as_expression() {
                            self.nested_in(expression);
                        }
                    }
                    Some(JSXAttributeValue::Element(element)) => self.element_expressions(element),
                    Some(JSXAttributeValue::Fragment(fragment)) => {
                        self.children_expressions(&fragment.children);
                    }
                    Some(JSXAttributeValue::StringLiteral(_)) | None => {}
                },
                JSXAttributeItem::SpreadAttribute(spread) => self.nested_in(&spread.argument),
            }
        }
        if children == Some(solid_semantic::ShowChildren::Callback) {
            // A lowered callback's body is the consequent, a root of its own.
            let key = RootKey::ShowCallbackBody {
                show: element.node_id(),
            };
            let (plan, span) = match self.show_callback_body(element) {
                Ok((plan, span)) => (Ok(plan), span),
                Err(error) => (Err(error), element.span),
            };
            let body = match crate::show::callback_body(element) {
                Some(crate::show::Jsx::Element(body)) => body.node_id(),
                Some(crate::show::Jsx::Fragment(body)) => body.node_id(),
                None => element.node_id(),
            };
            self.register(key, body, span, plan, RootSite::Expression);
            if let Some(callback) = self
                .shows
                .and_then(|shows| shows.callback(element.node_id()))
            {
                self.plans.show_callbacks.insert(callback.container);
            }
            if let Some(body) = crate::show::callback_body(element) {
                self.nested_roots(key, |builder| match body {
                    crate::show::Jsx::Element(body) => builder.element_expressions(body),
                    crate::show::Jsx::Fragment(body) => {
                        builder.children_expressions(&body.children)
                    }
                });
            }
            return;
        }
        if show_body {
            // A lowered `<Show>`'s children are its consequent's fragment, a root of its own.
            let key = RootKey::ShowBody {
                show: element.node_id(),
            };
            let plan = self.show_body(element).map(PlanNode::Fragment);
            self.register(
                key,
                element.node_id(),
                element.span,
                plan,
                RootSite::Expression,
            );
            self.nested_roots(key, |builder| {
                builder.children_expressions(&element.children);
            });
            return;
        }
        self.children_expressions(&element.children);
    }

    fn children_expressions<'a>(&mut self, children: &[JSXChild<'a>]) {
        for child in children {
            match child {
                // Another renderer's element is a root of its own, nested in this one.
                JSXChild::Element(element)
                    if !self.plans.foreign.is_empty()
                        && self.plans.foreign.contains(&element.node_id()) =>
                {
                    self.visit_jsx_element(element);
                }
                JSXChild::Element(element) => self.element_expressions(element),
                JSXChild::Fragment(fragment) => self.children_expressions(&fragment.children),
                JSXChild::ExpressionContainer(container) => {
                    if let Some(expression) = container.expression.as_expression() {
                        self.nested_in(expression);
                    }
                }
                JSXChild::Spread(spread) => self.nested_in(&spread.expression),
                JSXChild::Text(_) => {}
            }
        }
    }

    /// Plans the roots in one of a root's expressions, if it holds any.
    fn nested_in(&mut self, expression: &Expression<'_>) {
        if self
            .jsx
            .get(expression.node_id())
            .is_some_and(|dynamic| dynamic.has_jsx)
        {
            self.visit_expression(expression);
        }
    }

    pub(crate) fn element(&self, element: &JSXElement<'_>) -> Result<Element, Unsupported> {
        let opening = &element.opening_element;
        let tag = native_tag(&opening.name).expect("a native tag");
        let universal = self.options.universal_tag(&tag);
        let mut flags = ElementFlags::default();
        let mut attrs = Vec::with_capacity(opening.attributes.len());
        let mut xmlns = None;
        let mut removed = None;
        let mut children_attribute: Option<&JSXAttribute<'_>> = None;
        // With a spread, every attribute but `ref` is a prop of the one value `spread` applies.
        let mut spread = opening
            .attributes
            .iter()
            .find_map(|item| match item {
                JSXAttributeItem::SpreadAttribute(spread) => Some(spread.span.start),
                JSXAttributeItem::Attribute(_) => None,
            })
            .map(|offset| Spread {
                entries: Vec::with_capacity(opening.attributes.len()),
                offset,
            });
        if spread.is_some() {
            // Babel's `detectExpressions` and claim contract count a spread as both.
            flags.expression_attrs = true;
            flags.claim_target = matches!(tag.as_str(), "a" | "form");
        }
        // A `<select>`'s first `value` attribute (the one `selection` reads), and the slot planned
        // from it: the attribute SSR leaves out of a bound select.
        let select_value = (tag == "select" && spread.is_none())
            .then(|| {
                opening.attributes.iter().find_map(|item| match item {
                    JSXAttributeItem::Attribute(attribute) => matches!(
                        &attribute.name,
                        JSXAttributeName::Identifier(name) if name.name == "value"
                    )
                    .then(|| attribute.node_id()),
                    JSXAttributeItem::SpreadAttribute(_) => None,
                })
            })
            .flatten();
        let mut select_slot = None;
        let mut select_start = None;
        for item in &opening.attributes {
            // The value attribute planned a slot if the slots grew while it was planned.
            if let Some(start) = select_start.take()
                && attrs.len() > start
            {
                select_slot = Some(start);
            }
            if let JSXAttributeItem::Attribute(attribute) = item
                && Some(attribute.node_id()) == select_value
            {
                select_start = Some(attrs.len());
            }
            let attribute = match item {
                JSXAttributeItem::Attribute(attribute) => attribute,
                JSXAttributeItem::SpreadAttribute(item) => {
                    let facts = self.dynamic(&item.argument)?;
                    let opens_marked = self
                        .jsx
                        .get(item.node_id())
                        .is_some_and(|spread| spread.opens_marked);
                    let plain_call = is_plain_zero_arg_call(&item.argument);
                    let form = if opens_marked {
                        SpreadForm::Marked
                    } else if !facts.is_dynamic(false, true) {
                        SpreadForm::Raw
                    } else if plain_call {
                        SpreadForm::Callee
                    } else {
                        SpreadForm::Thunk
                    };
                    spread
                        .as_mut()
                        .expect("found above")
                        .entries
                        .push(SpreadEntry::Source {
                            value: ExprRef(item.argument.node_id()),
                            span: item.span,
                            form,
                            dynamic: facts.is_dynamic(false, false),
                            plain_call,
                        });
                    continue;
                }
            };
            let name = match &attribute.name {
                JSXAttributeName::Identifier(name) => name.name.to_string(),
                JSXAttributeName::NamespacedName(name) => {
                    format!("{}:{}", name.namespace.name, name.name.name)
                }
            };
            if RemovedAttribute::is_removed(&name) {
                if removed.is_none() {
                    removed = Some(RemovedAttribute {
                        key: name.clone(),
                        span: attribute.span,
                    });
                }
                if !universal {
                    continue;
                }
            }
            // Without a spread, the last `children` attribute (unless a later `textContent`
            // resets it) is the child of an element without JSX children; it is never written.
            if spread.is_none() && matches!(&attribute.name, JSXAttributeName::Identifier(_)) {
                if name == "children" {
                    let span = attribute.span;
                    let (folded, child) = match &attribute.value {
                        Some(JSXAttributeValue::ExpressionContainer(container)) => {
                            // Babel's `detectExpressions` reads the attributes as written: it
                            // counts as any other attribute, promoted to the child or not.
                            if !matches!(
                                container.expression,
                                JSXExpression::StringLiteral(_) | JSXExpression::NumericLiteral(_)
                            ) {
                                flags.expression_attrs = true;
                            }
                            let Some(expression) = container.expression.as_expression() else {
                                // The universal transform takes an empty one too: no child.
                                if universal {
                                    children_attribute = None;
                                }
                                continue;
                            };
                            children_attribute = Some(attribute);
                            match self.fold(expression)? {
                                Some((folded, _)) => (Some(InlineValue::Folded(folded)), None),
                                None => (None, Some(self.child_value(expression, span)?)),
                            }
                        }
                        Some(JSXAttributeValue::StringLiteral(literal)) => {
                            children_attribute = Some(attribute);
                            let text = literal
                                .value
                                .as_str()
                                .ok_or_else(|| Unsupported::new(literal.span, "lone surrogate"))?;
                            let text = decode_jsx_attribute_entities(text);
                            (Some(InlineValue::Text(text)), None)
                        }
                        // The universal transform writes a bare one as a prop like any other.
                        None if universal => (None, None),
                        _ => continue,
                    };
                    if folded.is_some() || child.is_some() {
                        let object = matches!(
                            &attribute.value,
                            Some(JSXAttributeValue::ExpressionContainer(container))
                                if matches!(container.expression, JSXExpression::ObjectExpression(_))
                        );
                        attrs.push(AttrSlot::Children(Box::new(ChildrenAttribute {
                            span,
                            folded,
                            child,
                            object,
                        })));
                        continue;
                    }
                }
                // The universal transform knows no `textContent`.
                if name == "textContent" && !universal {
                    children_attribute = None;
                }
            }
            if name == "xmlns" && xmlns.is_none() {
                xmlns = string_value(attribute.value.as_ref());
            }
            match name.as_str() {
                "is" => flags.custom_element = true,
                "loading" if matches!(tag.as_str(), "img" | "iframe") => flags.lazy_media = true,
                "href" if tag == "a" => flags.claim_target = true,
                "action" if tag == "form" => flags.claim_target = true,
                "$ServerOnly" => flags.server_only = true,
                _ => {}
            }
            match &attribute.name {
                JSXAttributeName::Identifier(identifier) => {
                    let local = identifier.name.as_str();
                    if matches!(local, "textContent" | "innerHTML" | "innerText")
                        || (tag == "select" && local == "value" && attribute.value.is_some())
                        || solid_html::stateful_beside_default(&tag, local, |other| {
                            has_attribute(&opening.attributes, other)
                        })
                    {
                        flags.runtime_named_attrs = true;
                    }
                    if local == "style"
                        && match &attribute.value {
                            Some(JSXAttributeValue::StringLiteral(_)) => true,
                            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                                !matches!(container.expression, JSXExpression::EmptyExpression(_))
                            }
                            _ => false,
                        }
                    {
                        flags.style_attribute = true;
                    }
                }
                JSXAttributeName::NamespacedName(namespaced) => {
                    if namespaced.namespace.name == "prop" {
                        flags.runtime_named_attrs = true;
                    }
                }
            }
            if let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
                && !matches!(
                    container.expression,
                    JSXExpression::StringLiteral(_) | JSXExpression::NumericLiteral(_)
                )
            {
                flags.expression_attrs = true;
            }
            // The universal transform takes a `children` attribute before the first spread that
            // reads nothing reactive as it does without a spread: never a prop, the element's
            // child when it has no JSX children.
            if universal
                && name == "children"
                && let Some(spread) = &spread
                && attribute.span.start < spread.offset
            {
                match &attribute.value {
                    Some(JSXAttributeValue::ExpressionContainer(container)) => {
                        match container.expression.as_expression() {
                            Some(expression)
                                if self.dynamic(expression)?.is_dynamic(false, true) => {}
                            Some(_) => children_attribute = Some(attribute),
                            None => children_attribute = None,
                        }
                    }
                    Some(JSXAttributeValue::StringLiteral(_)) => {
                        children_attribute = Some(attribute);
                    }
                    Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) | None => {
                    }
                }
            }
            if let Some(spread) = &mut spread {
                if let Some(slot) = self.spread_attribute(attribute, name, spread, universal)? {
                    attrs.push(slot);
                }
                continue;
            }
            // The internal hydration key is never output by the web renderers.
            if name == "_hk" && !universal {
                continue;
            }
            let span = attribute.span;
            let (value, expression) = match &attribute.value {
                None => (InlineValue::Bare, None),
                Some(JSXAttributeValue::StringLiteral(literal)) => {
                    let text = literal
                        .value
                        .as_str()
                        .ok_or_else(|| Unsupported::new(literal.span, "lone surrogate"))?;
                    (InlineValue::Text(decode_jsx_attribute_entities(text)), None)
                }
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    let Some(expression) = container.expression.as_expression() else {
                        // Empty containers are dropped.
                        continue;
                    };
                    // The universal transform takes a `ref` before it folds anything.
                    let fold = if universal && name == "ref" {
                        None
                    } else {
                        self.fold(expression)?
                    };
                    match fold {
                        Some((folded, literal)) => (
                            InlineValue::Folded(folded),
                            Some((ExprRef(expression.node_id()), literal)),
                        ),
                        None => {
                            let mut slot = self.runtime_attribute(name, expression, span)?;
                            if let AttrSlot::Write { name, child, .. } = &mut slot
                                && matches!(attribute.name, JSXAttributeName::Identifier(_))
                            {
                                if matches!(
                                    name.as_str(),
                                    "innerHTML" | "textContent" | "innerText"
                                ) {
                                    *child = Some(Box::new(self.child_value(expression, span)?));
                                } else if tag.eq_ignore_ascii_case("textarea")
                                    && matches!(name.as_str(), "value" | "defaultValue")
                                {
                                    // A textarea's default value is its content to the server,
                                    // read as a child expression is (folded as one).
                                    let mut insert =
                                        self.hole(container, expression, false, universal)?;
                                    insert.span = span;
                                    *child = Some(Box::new(insert));
                                }
                            }
                            attrs.push(slot);
                            continue;
                        }
                    }
                }
                Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => {
                    return Err(Unsupported::new(attribute.span, "JSX attribute value"));
                }
            };
            let text_span = match &attribute.value {
                Some(JSXAttributeValue::StringLiteral(literal)) => literal.span,
                _ => span,
            };
            attrs.push(AttrSlot::Inline {
                name,
                value,
                span,
                text_span,
                expression,
            });
        }
        if let Some(start) = select_start
            && attrs.len() > start
        {
            select_slot = Some(start);
        }
        if tag == "input" {
            flags.maybe_checkable = input_may_be_checkable(&opening.attributes);
        }
        let selection = match tag.as_str() {
            "select" | "option" if spread.is_none() => {
                self.selection(element, select_slot)?.map(Box::new)
            }
            _ => None,
        };
        if tag.contains('-') {
            flags.custom_element = true;
        }
        if matches!(tag.as_str(), "script" | "style") {
            flags.foreign_raw_text = self
                .foreign_raw_text
                .get_or_init(|| crate::foreign::raw_text_in_foreign_content(self.program))
                .contains(&element.node_id());
        }
        let promoted = match children_attribute {
            // The universal transform knows no void elements.
            Some(attribute)
                if element.children.is_empty()
                    && (universal || !solid_html::is_void_element(&tag)) =>
            {
                Some(self.children_attribute(attribute, universal)?)
            }
            _ => None,
        };
        flags.has_jsx_children = !element.children.is_empty() || promoted.is_some();
        flags.several_children = significant_children(&element.children) > 1;
        let mut children = Vec::with_capacity(element.children.len() + 1);
        let children_source = if let Some(child) = promoted {
            children.push(PlanNode::Insert(child));
            ChildrenSource::ChildrenAttribute
        } else {
            ChildrenSource::Jsx
        };
        for (index, child) in element.children.iter().enumerate() {
            match child {
                JSXChild::Text(text) => {
                    let span = text.span;
                    let text = trim_jsx_text(&text.value);
                    if !text.is_empty() {
                        children.push(PlanNode::Text { value: text, span });
                    }
                }
                JSXChild::ExpressionContainer(container) => {
                    let Some(expression) = container.expression.as_expression() else {
                        continue;
                    };
                    let follows_expression = self.follows_expression(&element.children, index);
                    children.push(PlanNode::Insert(self.hole(
                        container,
                        expression,
                        follows_expression,
                        universal,
                    )?));
                }
                JSXChild::Element(child) => match self.lowered_show(child) {
                    Some(lowering) => {
                        let follows = self.follows_expression(&element.children, index);
                        children.push(PlanNode::Insert(
                            self.show_insert(child, lowering, follows, universal)?,
                        ));
                    }
                    None => children.push(self.node(child, false, !universal)?),
                },
                // An error in legacy, which the emitter reports.
                JSXChild::Fragment(fragment) => {
                    children.push(PlanNode::Fragment(self.fragment(fragment, !universal)?));
                }
                JSXChild::Spread(spread) => {
                    let dynamic = self.dynamic(&spread.expression)?.is_dynamic(false, false);
                    children.push(PlanNode::Insert(Insert {
                        value: PlanExpr::Source(ExprRef(spread.expression.node_id())),
                        kind: if dynamic {
                            InsertKind::Dynamic
                        } else {
                            InsertKind::Once
                        },
                        span: spread.span,
                        folded: None,
                        literal: false,
                        follows_expression: false,
                        spread: true,
                        function: false,
                        bare_function: false,
                        renders_nodes: true,
                        hole: if dynamic { Hole::Thunk } else { Hole::Raw },
                    }));
                }
            }
        }
        Ok(Element {
            node: element.node_id(),
            span: element.span,
            tag,
            universal,
            attrs,
            spread,
            children,
            children_source,
            flags,
            xmlns,
            removed,
            selection,
        })
    }

    /// A `<select>`'s first `value` attribute (`slot`, the index of the slot planned from it),
    /// or an `<option>`'s value and `selected`.
    fn selection(
        &self,
        element: &JSXElement<'_>,
        slot: Option<usize>,
    ) -> Result<Option<Selection>, Unsupported> {
        let attributes = element
            .opening_element
            .attributes
            .iter()
            .filter_map(|item| match item {
                JSXAttributeItem::Attribute(attribute) => match &attribute.name {
                    JSXAttributeName::Identifier(name) => Some((name.name.as_str(), &**attribute)),
                    JSXAttributeName::NamespacedName(_) => None,
                },
                JSXAttributeItem::SpreadAttribute(_) => None,
            });
        if matches!(&element.opening_element.name, JSXElementName::Identifier(tag) if tag.name == "select")
        {
            return attributes
                .into_iter()
                .find(|(name, _)| *name == "value")
                .map(|(_, attribute)| {
                    Ok(Selection::Select {
                        slot,
                        value: self.selection_value(attribute)?,
                    })
                })
                .transpose();
        }
        let mut value = None;
        let mut selected = None;
        for (name, attribute) in attributes {
            if name != "value" && name != "selected" {
                continue;
            }
            let written = self.selection_value(attribute)?;
            if matches!(written, SelectionValue::Empty) {
                continue;
            }
            let slot = if name == "value" {
                &mut value
            } else {
                &mut selected
            };
            // Legacy reads one of several as written and another as its value.
            if slot.is_some() {
                return Err(Unsupported::new(
                    attribute.span,
                    "option with several values",
                ));
            }
            *slot = Some(written);
        }
        let value = match value {
            Some(value) => OptionValue::Attribute(value),
            None => self.option_text(&element.children)?,
        };
        Ok(Some(Selection::Option { value, selected }))
    }

    fn selection_value(&self, attribute: &JSXAttribute<'_>) -> Result<SelectionValue, Unsupported> {
        Ok(match &attribute.value {
            None => SelectionValue::Bare,
            Some(JSXAttributeValue::StringLiteral(literal)) => SelectionValue::Text {
                text: literal
                    .value
                    .as_str()
                    .ok_or_else(|| Unsupported::new(literal.span, "lone surrogate"))?
                    .to_owned(),
                span: literal.span,
            },
            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                let Some(expression) = container.expression.as_expression() else {
                    return Ok(SelectionValue::Empty);
                };
                let lookup = Lookup::new(self.values);
                let folded = static_jsx_expression(&container.expression, &lookup);
                lookup.check(container.span)?;
                SelectionValue::Expression {
                    value: ExprRef(expression.node_id()),
                    confident: self.fold(expression)?.map(|(value, _)| value),
                    folded,
                    boolean: match expression {
                        Expression::BooleanLiteral(literal) => Some(literal.value),
                        _ => None,
                    },
                }
            }
            Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => {
                return Err(Unsupported::new(attribute.span, "JSX attribute value"));
            }
        })
    }

    /// An `<option>`'s text, when it has no `value` (Babel's `optionHole`).
    fn option_text(&self, children: &[JSXChild<'_>]) -> Result<OptionValue, Unsupported> {
        let mut text = String::new();
        for child in children {
            match child {
                JSXChild::Text(raw) => {
                    text.push_str(&crate::text::decode_html_entities(&raw.value))
                }
                JSXChild::ExpressionContainer(container) => {
                    let Some(expression) = container.expression.as_expression() else {
                        continue;
                    };
                    let lookup = Lookup::new(self.values);
                    let folded = static_jsx_expression(&container.expression, &lookup);
                    lookup.check(container.span)?;
                    match folded {
                        Some(folded) => text.push_str(&folded.into_text()),
                        None if children.len() == 1 => {
                            return Ok(OptionValue::Child(ExprRef(expression.node_id())));
                        }
                        None => return Ok(OptionValue::Unknown),
                    }
                }
                JSXChild::Element(_) | JSXChild::Fragment(_) | JSXChild::Spread(_) => {
                    return Ok(OptionValue::Unknown);
                }
            }
        }
        Ok(OptionValue::Text(
            text.split_ascii_whitespace().collect::<Vec<_>>().join(" "),
        ))
    }

    /// A `children` attribute as the element's child: its expression as a hole, a string as
    /// the static text it is, as written.
    fn children_attribute(
        &self,
        attribute: &JSXAttribute<'_>,
        universal: bool,
    ) -> Result<Insert, Unsupported> {
        match &attribute.value {
            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                let expression = container.expression.as_expression().expect("checked");
                self.hole(container, expression, false, universal)
            }
            Some(JSXAttributeValue::StringLiteral(literal)) => {
                let text = literal
                    .value
                    .as_str()
                    .ok_or_else(|| Unsupported::new(literal.span, "lone surrogate"))?;
                // The universal transform decodes it as any attribute string.
                let text = if universal {
                    decode_jsx_attribute_entities(text)
                } else {
                    text.to_owned()
                };
                let value = StaticValue::String(text);
                Ok(Insert {
                    value: PlanExpr::Folded(value.clone()),
                    kind: InsertKind::Static,
                    span: literal.span,
                    folded: Some(value),
                    literal: true,
                    follows_expression: false,
                    spread: false,
                    function: false,
                    bare_function: false,
                    renders_nodes: false,
                    hole: Hole::Raw,
                })
            }
            _ => unreachable!("only promoted with a value"),
        }
    }

    /// An attribute of an element with a spread: a prop of the spread's value, or a `ref` slot
    /// (written after the spread). A `ref` without an expression is dropped.
    fn spread_attribute(
        &self,
        attribute: &JSXAttribute<'_>,
        name: String,
        spread: &mut Spread,
        universal: bool,
    ) -> Result<Option<AttrSlot>, Unsupported> {
        let span = attribute.span;
        let is_ref =
            matches!(&attribute.name, JSXAttributeName::Identifier(local) if local.name == "ref");
        if is_ref {
            return match &attribute.value {
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    match container.expression.as_expression() {
                        Some(expression) => {
                            self.runtime_attribute(name, expression, span).map(Some)
                        }
                        None => Ok(None),
                    }
                }
                // The universal transform sets a `ref` written without an expression as a prop.
                _ if !universal => Ok(None),
                _ => {
                    let (value, text_span) = match &attribute.value {
                        Some(JSXAttributeValue::StringLiteral(literal)) => {
                            let text = literal
                                .value
                                .as_str()
                                .ok_or_else(|| Unsupported::new(literal.span, "lone surrogate"))?;
                            (
                                SpreadValue::Text(decode_jsx_attribute_entities(text)),
                                literal.span,
                            )
                        }
                        _ => (SpreadValue::Bare, span),
                    };
                    spread.entries.push(SpreadEntry::Prop {
                        name,
                        span,
                        value,
                        text_span,
                    });
                    Ok(None)
                }
            };
        }
        let text_span = match &attribute.value {
            Some(JSXAttributeValue::StringLiteral(literal)) => literal.span,
            _ => span,
        };
        let value = match &attribute.value {
            None => SpreadValue::Bare,
            Some(JSXAttributeValue::StringLiteral(literal)) => {
                let text = literal
                    .value
                    .as_str()
                    .ok_or_else(|| Unsupported::new(literal.span, "lone surrogate"))?;
                SpreadValue::Text(decode_jsx_attribute_entities(text))
            }
            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                let Some(expression) = container.expression.as_expression() else {
                    return Err(Unsupported::new(container.span, "empty spread prop"));
                };
                let dynamic = self.dynamic(expression)?;
                let literal = match &container.expression {
                    JSXExpression::BooleanLiteral(literal) => Some(Confident::Bool(literal.value)),
                    JSXExpression::NumericLiteral(literal) => Some(Confident::Num(literal.value)),
                    JSXExpression::StringLiteral(literal) => literal
                        .value
                        .as_str()
                        .map(|text| Confident::Str(text.to_owned())),
                    _ => None,
                };
                SpreadValue::Expression {
                    value: ExprRef(expression.node_id()),
                    dynamic: dynamic.is_dynamic(false, true),
                    dynamic_with_tags: dynamic.is_dynamic(true, true),
                    literal,
                    jsx: matches!(
                        container.expression,
                        JSXExpression::JSXElement(_) | JSXExpression::JSXFragment(_)
                    ),
                    container: container.span,
                    called_function: is_called_function(expression),
                    fold: if universal {
                        self.in_place_fold(expression)?
                    } else {
                        None
                    },
                    condition: if universal
                        && self.options.wrap_conditionals
                        && dynamic.is_dynamic(false, true)
                        && is_condition_shape(expression)
                    {
                        Some(self.condition(expression)?)
                    } else {
                        None
                    },
                }
            }
            Some(JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_)) => {
                return Err(Unsupported::new(span, "JSX attribute value"));
            }
        };
        spread.entries.push(if name == "$key" {
            SpreadEntry::Key {
                span,
                value,
                text_span,
            }
        } else {
            SpreadEntry::Prop {
                name,
                span,
                value,
                text_span,
            }
        });
        Ok(None)
    }

    /// A child expression of a native element (`universal`: the universal renderer's): inlined
    /// when it folds, a hole otherwise.
    fn hole(
        &self,
        container: &JSXExpressionContainer<'_>,
        expression: &Expression<'_>,
        follows_expression: bool,
        universal: bool,
    ) -> Result<Insert, Unsupported> {
        let lookup = Lookup::new(self.values);
        let folded = static_jsx_expression(&container.expression, &lookup);
        lookup.check(container.span)?;
        let literal = static_jsx_expression(&container.expression, &Unbound).is_some();
        // Babel's `isDynamic(expr, { checkMember: true })` for a child: tags do not count.
        let dynamic = self.dynamic(expression)?.is_dynamic(false, true);
        let branches = if universal {
            Branches::Lowered
        } else {
            Branches::Source
        };
        let hole = if !dynamic {
            Hole::Raw
        } else if self.options.wrap_conditionals && is_condition_shape(expression) {
            Hole::Condition(self.condition_on(expression, branches)?)
        } else if is_plain_zero_arg_call(expression) {
            Hole::Callee
        } else {
            Hole::Thunk
        };
        let handed_on = match (&hole, expression) {
            (Hole::Callee, Expression::CallExpression(call)) => &call.callee,
            _ => expression,
        };
        Ok(Insert {
            value: PlanExpr::Source(ExprRef(expression.node_id())),
            kind: if folded.is_some() {
                InsertKind::Static
            } else if dynamic {
                InsertKind::Dynamic
            } else {
                InsertKind::Once
            },
            span: container.span,
            folded,
            literal,
            follows_expression,
            spread: false,
            function: is_function_shaped(expression),
            bare_function: matches!(
                handed_on,
                Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)
            ),
            renders_nodes: renders_nodes(expression),
            hole,
        })
    }

    /// A child property's value as a child hole (`span` the attribute's), its fold left to the
    /// attribute's.
    fn child_value(&self, expression: &Expression<'_>, span: Span) -> Result<Insert, Unsupported> {
        let dynamic = self.dynamic(expression)?.is_dynamic(false, true);
        let hole = if !dynamic {
            Hole::Raw
        } else if self.options.wrap_conditionals && is_condition_shape(expression) {
            Hole::Condition(self.condition(expression)?)
        } else {
            Hole::Thunk
        };
        Ok(Insert {
            value: PlanExpr::Source(ExprRef(expression.node_id())),
            kind: if dynamic {
                InsertKind::Dynamic
            } else {
                InsertKind::Once
            },
            span,
            folded: None,
            literal: false,
            follows_expression: false,
            spread: false,
            function: is_function_shaped(expression),
            bare_function: false,
            renders_nodes: renders_nodes(expression),
            hole,
        })
    }

    /// Babel's `transformCondition` decisions for a conditional or logical hole.
    pub(crate) fn condition(&self, expression: &Expression<'_>) -> Result<Condition, Unsupported> {
        self.condition_on(expression, Branches::Source)
    }

    /// [`Builder::condition`], each branch read as `branches` says.
    pub(crate) fn condition_on(
        &self,
        expression: &Expression<'_>,
        branches: Branches,
    ) -> Result<Condition, Unsupported> {
        match expression {
            Expression::ConditionalExpression(conditional) => {
                let branch_dynamic = self.branch_dynamic(&conditional.consequent, branches)?
                    || self.branch_dynamic(&conditional.alternate, branches)?;
                if !branch_dynamic || !self.test_dynamic(&conditional.test, branches)? {
                    return Ok(Condition::Unchanged);
                }
                Ok(Condition::Ternary {
                    booleanize: !is_boolean_expression(&conditional.test),
                    consequent: self.branch(&conditional.consequent, branches)?,
                    alternate: self.branch(&conditional.alternate, branches)?,
                })
            }
            Expression::LogicalExpression(logical) => {
                if logical.operator != LogicalOperator::And {
                    return Ok(match &logical.left {
                        left @ Expression::LogicalExpression(_) => {
                            Condition::Chain(Box::new(self.logical_chain(left, branches)?))
                        }
                        _ => Condition::Unchanged,
                    });
                }
                self.logical_chain(expression, branches)
            }
            _ => Ok(Condition::Unchanged),
        }
    }

    /// The left-spine walk of a logical chain, down to the `&&` it memoizes.
    fn logical_chain(
        &self,
        expression: &Expression<'_>,
        branches: Branches,
    ) -> Result<Condition, Unsupported> {
        let Expression::LogicalExpression(logical) = expression else {
            return Ok(Condition::Unchanged);
        };
        if logical.operator != LogicalOperator::And {
            return Ok(match &logical.left {
                left @ Expression::LogicalExpression(_) => {
                    Condition::Chain(Box::new(self.logical_chain(left, branches)?))
                }
                _ => Condition::Unchanged,
            });
        }
        if !self.branch_dynamic(&logical.right, branches)?
            || !self.test_dynamic(&logical.left, branches)?
        {
            return Ok(Condition::Unchanged);
        }
        Ok(Condition::And {
            bool_left: is_boolean_expression(&logical.left),
        })
    }

    fn branch(
        &self,
        branch: &Expression<'_>,
        branches: Branches,
    ) -> Result<Option<Box<Condition>>, Unsupported> {
        Ok(if is_condition_shape(branch) {
            Some(Box::new(self.condition_on(branch, branches)?))
        } else {
            None
        })
    }

    /// Whether a condition's test reads something reactive, tags not counted: as written, or
    /// as lowered (an element or component a call, so reactive).
    pub(crate) fn test_dynamic(
        &self,
        test: &Expression<'_>,
        branches: Branches,
    ) -> Result<bool, Unsupported> {
        let dynamic = self.dynamic(test)?;
        if branches == Branches::Lowered && dynamic.has_jsx {
            if contains_fragment(test) {
                return Err(Unsupported::new(
                    test.span(),
                    "fragment in a condition test",
                ));
            }
            if contains_element(test) {
                return Ok(true);
            }
        }
        Ok(dynamic.is_dynamic(false, false))
    }

    /// Whether a condition's branch reads something reactive, tags counted.
    pub(crate) fn branch_dynamic(
        &self,
        branch: &Expression<'_>,
        branches: Branches,
    ) -> Result<bool, Unsupported> {
        let dynamic = self.dynamic(branch)?;
        if branches == Branches::Source || !dynamic.has_jsx {
            return Ok(dynamic.is_dynamic(true, true));
        }
        match branch {
            // An element or a component lowers to a call, a static marker before it kept.
            Expression::JSXElement(_) => Ok(!dynamic.marked),
            Expression::JSXFragment(fragment) => {
                self.lowered_fragment_dynamic(fragment, dynamic.marked)
            }
            // Elsewhere the tagless answer skips the JSX: an element inside lowers to a call, a
            // fragment to its value, read with no marker (one only passes values on: a
            // condition, a logical expression, an array, a sequence; anywhere else is refused).
            _ if contains_fragment(branch) => {
                if dynamic.marked {
                    return Ok(false);
                }
                if dynamic.is_dynamic(false, false) || contains_element(branch) {
                    return Ok(true);
                }
                let Some(fragments) = fragments(branch) else {
                    return Err(Unsupported::new(
                        branch.span(),
                        "fragment inside a condition branch",
                    ));
                };
                for fragment in fragments {
                    if self.nested_fragment_dynamic(fragment)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            _ => Ok(dynamic.is_dynamic(true, true)),
        }
    }

    /// Whether the value a fragment lowers to (legacy's `lower_fragment`: `[]`, its one child's
    /// value, or an array of them) reads something reactive, tags counted.
    fn lowered_fragment_dynamic(
        &self,
        fragment: &JSXFragment<'_>,
        marked: bool,
    ) -> Result<bool, Unsupported> {
        self.lowered_children_dynamic(&fragment.children, marked)
    }

    /// [`Builder::lowered_fragment_dynamic`] for a fragment of `children`.
    pub(crate) fn lowered_children_dynamic(
        &self,
        children: &[JSXChild<'_>],
        marked: bool,
    ) -> Result<bool, Unsupported> {
        let values = self.lowered_child_values(children)?;
        Ok(match values.as_slice() {
            [] => false,
            [(value, _)] => *value,
            values => !marked && values.iter().any(|(_, element)| *element),
        })
    }

    /// Whether a fragment nested in a branch (not the branch itself) lowers to something
    /// reactive: its value is read with no marker, its one child's included.
    fn nested_fragment_dynamic(&self, fragment: &JSXFragment<'_>) -> Result<bool, Unsupported> {
        Ok(self
            .lowered_child_values(&fragment.children)?
            .iter()
            .any(|(_, element)| *element))
    }

    /// Each child's lowered value alone, and read with no marker (as an element of the array of
    /// several, or anywhere it is not the branch: a marked child left raw counts as written).
    fn lowered_child_values(
        &self,
        children: &[JSXChild<'_>],
    ) -> Result<Vec<(bool, bool)>, Unsupported> {
        let mut values = Vec::with_capacity(children.len());
        for child in children {
            values.push(match child {
                JSXChild::Text(text) => {
                    if trim_jsx_text(&text.value).is_empty() {
                        continue;
                    }
                    (false, false)
                }
                JSXChild::ExpressionContainer(container) => {
                    let Some(expression) = container.expression.as_expression() else {
                        continue;
                    };
                    let fact = self.dynamic(expression)?;
                    let marked_raw = fact.marked && !fact.is_dynamic(false, true);
                    let value =
                        self.lowered_child_dynamic(expression, fact.is_dynamic(false, true))?;
                    (value, value || (marked_raw && fact.is_dynamic(true, false)))
                }
                JSXChild::Spread(spread) => {
                    let expression = &spread.expression;
                    let value = self.lowered_child_dynamic(
                        expression,
                        self.dynamic(expression)?.is_dynamic(false, false),
                    )?;
                    (value, value)
                }
                JSXChild::Element(_) => (true, true),
                JSXChild::Fragment(fragment) => (
                    self.lowered_fragment_dynamic(fragment, false)?,
                    self.nested_fragment_dynamic(fragment)?,
                ),
            });
        }
        Ok(values)
    }

    /// Whether a fragment's expression or spread child, as lowered, reads something reactive:
    /// a dynamic one behind `memo` (a call), or its thunk or callee without a memo helper; a
    /// static one as written.
    fn lowered_child_dynamic(
        &self,
        expression: &Expression<'_>,
        dynamic: bool,
    ) -> Result<bool, Unsupported> {
        // JSX in the child stays raw for the deferred walk: a static child is its source
        // expression, JSX counted as a tag; a dynamic one is behind `memo`.
        if contains_jsx(|find| find.visit_expression(expression)) {
            return match (dynamic, self.options.memo_wrapper) {
                (false, _) => Ok(self.dynamic(expression)?.is_dynamic(true, true)),
                (true, true) => Ok(true),
                (true, false) => Err(Unsupported::new(
                    expression.span(),
                    "JSX in a fragment of a condition branch",
                )),
            };
        }
        if !dynamic || self.options.memo_wrapper {
            return Ok(dynamic);
        }
        // Without a memo helper the child is a thunk, or the callee of a plain zero-argument
        // call (an identifier or a function here).
        match expression {
            Expression::CallExpression(call) if call.arguments.is_empty() => match &call.callee {
                Expression::Identifier(_)
                | Expression::ArrowFunctionExpression(_)
                | Expression::FunctionExpression(_) => Ok(false),
                Expression::CallExpression(_)
                | Expression::StaticMemberExpression(_)
                | Expression::ComputedMemberExpression(_)
                | Expression::PrivateFieldExpression(_) => Ok(false),
                callee => Err(Unsupported::new(
                    callee.span(),
                    "callee of a fragment child in a condition branch",
                )),
            },
            _ => Ok(false),
        }
    }

    pub(crate) fn dynamic(&self, expression: &Expression<'_>) -> Result<Dynamic, Unsupported> {
        self.jsx
            .get(expression.node_id())
            .ok_or_else(|| Unsupported::new(expression.span(), "unclassified expression"))
    }

    /// An attribute expression's compile-time value (Babel's `evaluateAndInline`), and whether
    /// it was a literal as written; `None` when it is written at runtime.
    fn fold(&self, expression: &Expression<'_>) -> Result<Option<(Confident, bool)>, Unsupported> {
        let span = expression.span();
        match expression {
            Expression::StringLiteral(literal) => literal
                .value
                .as_str()
                .map(|text| Some((Confident::Str(text.to_owned()), true)))
                .ok_or_else(|| Unsupported::new(span, "lone surrogate")),
            Expression::NumericLiteral(literal) => Ok(Some((Confident::Num(literal.value), true))),
            Expression::BooleanLiteral(literal) => Ok(Some((Confident::Bool(literal.value), true))),
            // Babel folds the property values of an object in place (`object_value`).
            Expression::NullLiteral(_) | Expression::ObjectExpression(_) => Ok(None),
            _ => {
                let lookup = Lookup::new(self.values);
                let value = evaluate_confident(expression, &lookup);
                lookup.check(span)?;
                Ok(match value {
                    Some(ConfidentValue::Str(text)) => Some((Confident::Str(text), false)),
                    Some(ConfidentValue::Num(value)) => Some((Confident::Num(value), false)),
                    Some(ConfidentValue::Bool(value)) => Some((Confident::Bool(value), false)),
                    Some(ConfidentValue::Nullish | ConfidentValue::Object) | None => None,
                })
            }
        }
    }

    /// What Babel's `evaluateAndInline` makes of a value in place: a confident value that is not
    /// a literal folds to one, an object's confident property values fold (nested objects too).
    fn in_place_fold(&self, expression: &Expression<'_>) -> Result<Option<Fold>, Unsupported> {
        if let Expression::ObjectExpression(object) = expression {
            let object = self.object_value(object)?;
            let folds: Vec<(u32, Fold)> = object
                .properties
                .iter()
                .enumerate()
                .filter_map(|(index, property)| Some((index as u32, property.fold.clone()?)))
                .collect();
            return Ok((!folds.is_empty()).then_some(Fold::Object(folds)));
        }
        Ok(match self.fold(expression)? {
            Some((confident, false)) => Some(Fold::Literal(confident)),
            Some((_, true)) | None => None,
        })
    }

    /// An attribute written at runtime: a ref, an event handler, or a write.
    fn runtime_attribute(
        &self,
        name: String,
        expression: &Expression<'_>,
        span: Span,
    ) -> Result<AttrSlot, Unsupported> {
        let value = PlanExpr::Source(ExprRef(expression.node_id()));
        let object = match expression {
            Expression::ObjectExpression(object) => Some(Box::new(self.object_value(object)?)),
            _ => None,
        };
        if object.as_ref().is_some_and(|object| object.folds())
            && (name == "ref" || is_event_name(&name))
        {
            return Err(Unsupported::new(span, "folded object handler"));
        }
        // Legacy's pre-pass makes a bare `this` the `_self$` identifier, which a ref or handler
        // reads as a binding.
        let bare_this = |value: &Expression<'_>| {
            matches!(value.get_inner_expression(), Expression::ThisExpression(_))
        };
        if (name == "ref" || is_event_name(&name))
            && (bare_this(expression)
                || matches!(expression, Expression::ArrayExpression(array)
                if array.elements.iter().any(|element| {
                    element.as_expression().is_some_and(bare_this)
                })))
        {
            return Err(Unsupported::new(span, "this as a ref or handler"));
        }
        if name == "ref" {
            let kind = self.ref_kind(expression)?;
            // An assignable target is read twice (its value, then the assignment); a ref that is
            // JSX itself is returned from the `_$ref` thunk without its TypeScript wrappers.
            if contains_jsx(|find| find.visit_expression(expression))
                && (kind == RefKind::Assignable || is_jsx(expression.get_inner_expression()))
            {
                return Err(Unsupported::new(span, "JSX in a ref"));
            }
            return Ok(AttrSlot::Ref(RefShape {
                value,
                kind,
                span,
                calls: calls_outside_functions(expression),
            }));
        }
        if is_event_name(&name) {
            let resolvable = match expression {
                Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_) => true,
                Expression::Identifier(identifier) => self
                    .binding(identifier)?
                    .is_some_and(|binding| binding.is_function),
                _ => false,
            };
            let bound = match expression {
                Expression::ArrayExpression(array) => array
                    .elements
                    .first()
                    .and_then(ArrayExpressionElement::as_expression)
                    .map(|handler| BoundHandler {
                        handler_plain: is_plain_handler(handler),
                        data_plain: array
                            .elements
                            .get(1)
                            .and_then(ArrayExpressionElement::as_expression)
                            .map(is_plain_handler),
                    }),
                _ => None,
            };
            return Ok(AttrSlot::Event {
                name,
                handler: Handler {
                    value,
                    data: None,
                    resolvable,
                    plain: is_plain_handler(expression),
                    bound,
                    called_function: is_called_function(expression),
                },
                delegated: false,
                span,
                dynamic: self.dynamic(expression)?.is_dynamic(false, true),
            });
        }
        let class_array = match expression {
            Expression::ArrayExpression(array) if name == "class" => {
                self.class_array(array, span)?.map(Box::new)
            }
            _ => None,
        };
        let dynamic = self.dynamic(expression)?;
        let lookup = Lookup::new(self.values);
        let evaluated = evaluate_confident(expression, &lookup);
        let confident = evaluated.is_some();
        let nullish = matches!(evaluated, Some(ConfidentValue::Nullish));
        lookup.check(span)?;
        Ok(AttrSlot::Write {
            name,
            value,
            kind: WriteKind::Attribute,
            dynamic: dynamic.is_dynamic(false, false),
            dynamic_with_tags: dynamic.is_dynamic(true, false),
            span,
            marked: dynamic.marked,
            confident,
            fresh: is_fresh_value(expression),
            null: matches!(expression, Expression::NullLiteral(_)),
            nullish,
            template: matches!(expression, Expression::TemplateLiteral(template)
                if template.quasis.iter().all(|quasi| quasi.value.cooked
                    .is_none_or(|cooked| cooked.as_str().is_some()))),
            // A statement body needs a brace.
            function_body: may_contain(self.source, span, "{")
                && holds_function_body(|find| find.visit_expression(expression)),
            jsx: dynamic.has_jsx,
            called_function: is_called_function(expression),
            object,
            class_array,
            child: None,
        })
    }

    /// An object attribute value, property by property. Refused: JSX inside (its output place
    /// depends on how the object is split), methods and accessors.
    fn object_value(&self, object: &ObjectExpression<'_>) -> Result<ObjectValue, Unsupported> {
        if contains_jsx(|find| find.visit_object_expression(object)) {
            return Err(Unsupported::new(object.span, "JSX in an object attribute"));
        }
        let mut properties = Vec::with_capacity(object.properties.len());
        for property in &object.properties {
            let property = match property {
                ObjectPropertyKind::SpreadProperty(spread) => {
                    properties.push(ObjectProperty {
                        span: spread.span,
                        key: ObjectKey::Spread,
                        value: ExprRef(spread.argument.node_id()),
                        evaluated: None,
                        nullish: false,
                        fold: None,
                        dynamic: true,
                        marked: false,
                        unary: false,
                        assigns_identifier: false,
                        called_function: false,
                    });
                    continue;
                }
                ObjectPropertyKind::ObjectProperty(property) => property,
            };
            if property.method || property.kind != PropertyKind::Init {
                return Err(Unsupported::new(property.span, "object method attribute"));
            }
            let value = &property.value;
            let key = match &property.key {
                PropertyKey::StaticIdentifier(identifier) => ObjectKey::Static {
                    name: identifier.name.to_string(),
                    quoted: false,
                },
                PropertyKey::StaticStringLiteral(literal) => match literal.value.as_str() {
                    Some(name) => ObjectKey::Static {
                        name: name.to_owned(),
                        quoted: true,
                    },
                    None => ObjectKey::Unnamed { quoted: true },
                },
                PropertyKey::StaticNumericLiteral(_) => match property
                    .key
                    .static_name()
                    .and_then(|name| name.as_str().map(str::to_owned))
                {
                    Some(name) => ObjectKey::Static {
                        name,
                        quoted: false,
                    },
                    None => ObjectKey::Unnamed { quoted: false },
                },
                PropertyKey::StaticBigIntLiteral(_) | PropertyKey::PrivateIdentifier(_) => {
                    ObjectKey::Unnamed { quoted: false }
                }
                key => {
                    let key = key.as_expression().expect("a computed key");
                    ObjectKey::Computed {
                        confident: self.evaluate(key, property.span)?.is_some(),
                        dynamic: self.dynamic(key)?.is_dynamic(false, false),
                    }
                }
            };
            let evaluated = self.evaluate(value, property.span)?;
            let fold = match value {
                Expression::StringLiteral(_)
                | Expression::NumericLiteral(_)
                | Expression::BooleanLiteral(_)
                | Expression::NullLiteral(_) => None,
                Expression::ObjectExpression(nested) => {
                    let folds: Vec<(u32, Fold)> = self
                        .object_value(nested)?
                        .properties
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, property)| Some((index as u32, property.fold?)))
                        .collect();
                    (!folds.is_empty()).then_some(Fold::Object(folds))
                }
                _ => match &evaluated {
                    Some(ConfidentValue::Str(text)) => {
                        Some(Fold::Literal(Confident::Str(text.clone())))
                    }
                    Some(ConfidentValue::Num(number)) => {
                        Some(Fold::Literal(Confident::Num(*number)))
                    }
                    Some(ConfidentValue::Bool(flag)) => Some(Fold::Literal(Confident::Bool(*flag))),
                    Some(ConfidentValue::Nullish | ConfidentValue::Object) | None => None,
                },
            };
            let dynamic = self.dynamic(value)?;
            properties.push(ObjectProperty {
                span: property.span,
                key,
                value: ExprRef(value.node_id()),
                evaluated,
                nullish: match value {
                    Expression::NullLiteral(_) => true,
                    Expression::Identifier(identifier) => identifier.name == "undefined",
                    _ => false,
                },
                fold,
                dynamic: dynamic.is_dynamic(false, false),
                marked: !property.shorthand && dynamic.marked,
                unary: matches!(value, Expression::UnaryExpression(_)),
                assigns_identifier: matches!(value, Expression::AssignmentExpression(assignment)
                    if matches!(assignment.left, AssignmentTarget::AssignmentTargetIdentifier(_))),
                called_function: is_called_function(value),
            });
        }
        Ok(ObjectValue { properties })
    }

    /// `class={["a", { b: c }]}`: string literals, then one object (Babel splits only that).
    fn class_array(
        &self,
        array: &ArrayExpression<'_>,
        span: Span,
    ) -> Result<Option<ClassArray>, Unsupported> {
        let mut strings = Vec::new();
        for element in &array.elements {
            match element {
                ArrayExpressionElement::StringLiteral(literal) => match literal.value.as_str() {
                    Some(text) => strings.push(text.to_owned()),
                    None => break,
                },
                _ => break,
            }
        }
        if strings.is_empty() || strings.len() + 1 != array.elements.len() {
            return Ok(None);
        }
        let Some(ArrayExpressionElement::ObjectExpression(object)) = array.elements.last() else {
            return Ok(None);
        };
        if contains_jsx(|find| find.visit_array_expression(array)) {
            return Err(Unsupported::new(span, "JSX in an object attribute"));
        }
        Ok(Some(ClassArray {
            strings,
            object: self.object_value(object)?,
        }))
    }

    /// `evaluate_confident` with the bindings the transform sees.
    pub(crate) fn evaluate(
        &self,
        expression: &Expression<'_>,
        span: Span,
    ) -> Result<Option<ConfidentValue>, Unsupported> {
        let lookup = Lookup::new(self.values);
        let value = evaluate_confident(expression, &lookup);
        lookup.check(span)?;
        Ok(value)
    }

    /// How a `ref` applies, through `!` and `as` (which it drops).
    fn ref_kind(&self, mut expression: &Expression<'_>) -> Result<RefKind, Unsupported> {
        loop {
            expression = match expression {
                Expression::TSNonNullExpression(inner) => &inner.expression,
                Expression::TSAsExpression(inner) => &inner.expression,
                _ => break,
            };
        }
        Ok(match expression {
            Expression::ArrowFunctionExpression(_)
            | Expression::FunctionExpression(_)
            | Expression::ArrayExpression(_) => RefKind::Callable,
            Expression::Identifier(identifier) => {
                if self
                    .binding(identifier)?
                    .is_some_and(|binding| binding.is_const)
                {
                    RefKind::Callable
                } else {
                    RefKind::Assignable
                }
            }
            Expression::StaticMemberExpression(member)
                if !member.optional || matches!(member.object, Expression::Identifier(_)) =>
            {
                RefKind::Assignable
            }
            Expression::ComputedMemberExpression(member) if !member.optional => RefKind::Assignable,
            // Legacy has no assignment for these and fails.
            Expression::StaticMemberExpression(_) | Expression::ComputedMemberExpression(_) => {
                return Err(Unsupported::new(expression.span(), "optional member ref"));
            }
            _ => RefKind::Other,
        })
    }

    /// The binding an identifier of the root sees (no module-constant fallback).
    pub(crate) fn binding(
        &self,
        identifier: &IdentifierReference<'_>,
    ) -> Result<Option<&solid_semantic::BindingFacts>, Unsupported> {
        match self.values.get(identifier.node_id()) {
            Some(Visible::Unknown) | None => Err(Unsupported::new(
                identifier.span,
                "binding the transform may not see",
            )),
            Some(visible) => Ok(visible.binding()),
        }
    }
}

/// Identifiers answered from the static-values fact; a reference the fact cannot answer makes
/// the evaluation unsupported.
struct Lookup<'f> {
    values: &'f StaticValues,
    unknown: Cell<bool>,
}

impl<'f> Lookup<'f> {
    fn new(values: &'f StaticValues) -> Self {
        Self {
            values,
            unknown: Cell::new(false),
        }
    }

    fn visible(&self, identifier: &IdentifierReference<'_>) -> Option<&'f Visible> {
        match self.values.get(identifier.node_id()) {
            Some(Visible::Unknown) | None => {
                self.unknown.set(true);
                None
            }
            Some(visible) => Some(visible),
        }
    }

    fn check(&self, span: oxc_span::Span) -> Result<(), Unsupported> {
        if self.unknown.get() {
            Err(Unsupported::new(span, "binding the transform may not see"))
        } else {
            Ok(())
        }
    }
}

impl Resolve for Lookup<'_> {
    fn value(&self, identifier: &IdentifierReference<'_>) -> Option<StaticValue> {
        self.visible(identifier)?.value().cloned()
    }

    fn flag(&self, identifier: &IdentifierReference<'_>) -> Option<bool> {
        self.visible(identifier)?.flag()
    }
}

/// The tag of a native element, `None` for a component (a capitalized, `_` or `$` initial, a
/// member expression or `this`).
pub(crate) fn native_tag(name: &JSXElementName<'_>) -> Option<String> {
    match name {
        JSXElementName::Identifier(identifier) => Some(identifier.name.to_string()),
        JSXElementName::IdentifierReference(identifier) => {
            let first = identifier.name.chars().next()?;
            (!(first.is_ascii_uppercase() || first == '_' || first == '$'))
                .then(|| identifier.name.to_string())
        }
        JSXElementName::NamespacedName(name) => {
            Some(format!("{}:{}", name.namespace.name, name.name.name))
        }
        JSXElementName::MemberExpression(_) | JSXElementName::ThisExpression(_) => None,
    }
}

/// Whether the source text of a node spanned `span` may hold `needle`: a generated node (an
/// empty span) may hold anything.
fn may_contain(source: &str, span: Span, needle: &str) -> bool {
    span.is_empty() || source[span.start as usize..span.end as usize].contains(needle)
}

/// Collects the elements a plan leaves for another renderer ([`PlanNode::Foreign`]).
fn foreign_elements(node: &PlanNode, found: &mut rustc_hash::FxHashSet<NodeId>) {
    match node {
        PlanNode::Element(element) => {
            for child in &element.children {
                foreign_elements(child, found);
            }
        }
        PlanNode::Component(component) => {
            for child in &component.children {
                if let crate::ComponentChild::Node(child) = child {
                    foreign_elements(child, found);
                }
            }
        }
        PlanNode::Fragment(fragment) => {
            for child in &fragment.children {
                if let crate::FragmentChild::Node(child) = child {
                    foreign_elements(child, found);
                }
            }
        }
        PlanNode::Foreign(node) => {
            found.insert(*node);
        }
        PlanNode::Text { .. } | PlanNode::Insert(_) => {}
    }
}

/// Whether an attribute is written with this (identifier) name.
fn has_attribute(attributes: &[JSXAttributeItem<'_>], name: &str) -> bool {
    attributes.iter().any(|item| {
        matches!(item, JSXAttributeItem::Attribute(attribute)
            if matches!(&attribute.name, JSXAttributeName::Identifier(local) if local.name == name))
    })
}

/// A string attribute's raw value, or a string literal in a container.
fn string_value(value: Option<&JSXAttributeValue<'_>>) -> Option<String> {
    match value? {
        JSXAttributeValue::StringLiteral(literal) => literal.value.as_str().map(str::to_owned),
        JSXAttributeValue::ExpressionContainer(container) => match &container.expression {
            JSXExpression::StringLiteral(literal) => literal.value.as_str().map(str::to_owned),
            _ => None,
        },
        JSXAttributeValue::Element(_) | JSXAttributeValue::Fragment(_) => None,
    }
}

/// Whether a subtree holds a function whose body has statements (outside nested JSX, a root
/// of its own).
fn holds_function_body(visit: impl FnOnce(&mut FindFunctionBody)) -> bool {
    let mut find = FindFunctionBody(false);
    visit(&mut find);
    find.0
}

struct FindFunctionBody(bool);

impl<'a> Visit<'a> for FindFunctionBody {
    fn visit_function_body(&mut self, body: &FunctionBody<'a>) {
        if body.statements.is_empty() {
            oxc_ast_visit::walk::walk_function_body(self, body);
        } else {
            self.0 = true;
        }
    }
    fn visit_jsx_element(&mut self, _: &JSXElement<'a>) {}
    fn visit_jsx_fragment(&mut self, _: &JSXFragment<'a>) {}
}

/// Whether a subtree holds JSX.
pub(crate) fn contains_jsx(visit: impl FnOnce(&mut FindJsx)) -> bool {
    let mut find = FindJsx(false);
    visit(&mut find);
    find.0
}

pub(crate) struct FindJsx(bool);

/// Whether an expression holds an element outside functions (a call once lowered).
fn contains_element(expression: &Expression<'_>) -> bool {
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn visit_jsx_element(&mut self, _: &JSXElement<'a>) {
            self.0 = true;
        }
        fn visit_function(&mut self, _: &Function<'a>, _: oxc_syntax::scope::ScopeFlags) {}
        fn visit_arrow_function_expression(&mut self, _: &ArrowFunctionExpression<'a>) {}
    }
    let mut find = Find(false);
    find.visit_expression(expression);
    find.0
}

/// The fragments whose values an expression reads (as [`contains_fragment`] finds them) where
/// the expression around them only passes values on (a condition, a logical expression, an array,
/// a sequence); `None` when one sits anywhere else.
fn fragments<'r, 'a>(expression: &'r Expression<'a>) -> Option<Vec<&'r JSXFragment<'a>>> {
    struct Find<'r, 'a>(Vec<&'r JSXFragment<'a>>, bool);
    impl<'r, 'a> Find<'r, 'a> {
        fn expression(&mut self, expression: &'r Expression<'a>) {
            match expression {
                Expression::JSXFragment(fragment) => self.0.push(fragment),
                Expression::JSXElement(_)
                | Expression::ArrowFunctionExpression(_)
                | Expression::FunctionExpression(_) => {}
                Expression::ParenthesizedExpression(inner) => self.expression(&inner.expression),
                Expression::ConditionalExpression(conditional) => {
                    self.expression(&conditional.test);
                    self.expression(&conditional.consequent);
                    self.expression(&conditional.alternate);
                }
                Expression::LogicalExpression(logical) => {
                    self.expression(&logical.left);
                    self.expression(&logical.right);
                }
                Expression::ArrayExpression(array) => {
                    for element in &array.elements {
                        if let Some(element) = element.as_expression() {
                            self.expression(element);
                        }
                    }
                }
                Expression::SequenceExpression(sequence) => {
                    for expression in &sequence.expressions {
                        self.expression(expression);
                    }
                }
                other => {
                    if contains_fragment(other) {
                        self.1 = true;
                    }
                }
            }
        }
    }
    let mut find = Find(Vec::new(), false);
    find.expression(expression);
    (!find.1).then_some(find.0)
}

/// Whether an expression holds a fragment whose value it reads: outside functions (which read
/// nothing when classified) and elements (calls once lowered).
fn contains_fragment(expression: &Expression<'_>) -> bool {
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn visit_jsx_fragment(&mut self, _: &JSXFragment<'a>) {
            self.0 = true;
        }
        fn visit_jsx_element(&mut self, _: &JSXElement<'a>) {}
        fn visit_function(&mut self, _: &Function<'a>, _: oxc_syntax::scope::ScopeFlags) {}
        fn visit_arrow_function_expression(&mut self, _: &ArrowFunctionExpression<'a>) {}
    }
    let mut find = Find(false);
    find.visit_expression(expression);
    find.0
}

/// Babel's `transformThis` on a root: every `this` its function owns (outside nested non-arrow
/// functions and classes), in expressions and in nested tags, the root's own tag aside.
struct ThisSites<'p> {
    root: RootKey,
    /// The root element, whose tag keeps its `this`.
    element: Option<NodeId>,
    sites: &'p mut FxHashMap<NodeId, RootKey>,
    found: bool,
}

impl<'a> Visit<'a> for ThisSites<'_> {
    fn visit_this_expression(&mut self, this: &ThisExpression) {
        self.sites.insert(this.node_id(), self.root);
        self.found = true;
    }
    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        if Some(element.node_id()) == self.element {
            // The root's own opening tag stays; its attributes and children do not.
            for attribute in &element.opening_element.attributes {
                self.visit_jsx_attribute_item(attribute);
            }
            for child in &element.children {
                self.visit_jsx_child(child);
            }
            return;
        }
        oxc_ast_visit::walk::walk_jsx_element(self, element);
    }
    fn visit_function(&mut self, _: &Function<'a>, _: oxc_syntax::scope::ScopeFlags) {}
    fn visit_class(&mut self, _: &Class<'a>) {}
}

/// An event handler that reads nothing when it is bound (dev mode wraps the others).
/// Whether evaluating `expression` calls anything (Babel's `callsOutsideFunctions`): a call,
/// `new`, a tagged template or `import()`, outside the functions in it.
fn calls_outside_functions(expression: &Expression<'_>) -> bool {
    #[derive(Default)]
    struct Calls(bool);
    impl<'a> Visit<'a> for Calls {
        fn visit_call_expression(&mut self, _: &CallExpression<'a>) {
            self.0 = true;
        }
        fn visit_import_expression(&mut self, _: &ImportExpression<'a>) {
            self.0 = true;
        }
        fn visit_new_expression(&mut self, _: &NewExpression<'a>) {
            self.0 = true;
        }
        fn visit_tagged_template_expression(&mut self, _: &TaggedTemplateExpression<'a>) {
            self.0 = true;
        }
        fn visit_function(&mut self, _: &Function<'a>, _: oxc_syntax::scope::ScopeFlags) {}
        fn visit_arrow_function_expression(&mut self, _: &ArrowFunctionExpression<'a>) {}
    }
    let mut calls = Calls::default();
    calls.visit_expression(expression);
    calls.0
}

fn is_plain_handler(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::Identifier(_)
            | Expression::ArrowFunctionExpression(_)
            | Expression::FunctionExpression(_)
            | Expression::StringLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
            | Expression::BigIntLiteral(_)
            | Expression::RegExpLiteral(_)
            | Expression::TemplateLiteral(_)
    )
}

/// A value that cannot hold a proxy (Babel's `wrapReadShallow` exemption).
fn is_fresh_value(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::StringLiteral(_)
        | Expression::TemplateLiteral(_)
        | Expression::BinaryExpression(_)
        | Expression::ObjectExpression(_) => true,
        Expression::ArrayExpression(array) => array.elements.iter().all(|element| {
            matches!(
                element,
                ArrayExpressionElement::StringLiteral(_)
                    | ArrayExpressionElement::TemplateLiteral(_)
                    | ArrayExpressionElement::ObjectExpression(_)
            )
        }),
        _ => false,
    }
}

fn is_jsx(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::JSXElement(_) | Expression::JSXFragment(_)
    )
}

/// `(() => ...)()` or `(function () { ... })()` with no arguments.
fn is_called_function(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::CallExpression(call)
    if call.arguments.is_empty()
        && matches!(
            call.callee,
            Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)
        ))
}

/// `onX` with an upper-case `X`.
fn is_event_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 2 && bytes[0] == b'o' && bytes[1] == b'n' && bytes[2].is_ascii_uppercase()
}

/// Whether an `<input>` may be a checkbox or radio: its `type` is missing (a text input), a
/// string naming another kind, or anything the compiler cannot read (an expression, a
/// namespaced `type`, a spread), which counts as possibly checkable.
fn input_may_be_checkable(attributes: &[JSXAttributeItem<'_>]) -> bool {
    let mut checkable = false;
    for attribute in attributes {
        let JSXAttributeItem::Attribute(attribute) = attribute else {
            return true;
        };
        match &attribute.name {
            JSXAttributeName::NamespacedName(name) => {
                if name.name.name == "type" {
                    return true;
                }
            }
            JSXAttributeName::Identifier(name) => {
                if name.name != "type" {
                    continue;
                }
                let literal = match &attribute.value {
                    None => None,
                    Some(JSXAttributeValue::StringLiteral(literal)) => literal.value.as_str(),
                    Some(JSXAttributeValue::ExpressionContainer(container)) => {
                        match &container.expression {
                            JSXExpression::StringLiteral(literal) => literal.value.as_str(),
                            _ => return true,
                        }
                    }
                    Some(_) => return true,
                };
                checkable = literal.is_some_and(|value| {
                    value.eq_ignore_ascii_case("checkbox") || value.eq_ignore_ascii_case("radio")
                });
            }
        }
    }
    checkable
}

impl Builder<'_, '_> {
    /// Whether the raw sibling before `index` is a non-empty expression container (a lowered
    /// `<Show>` is one by then).
    fn follows_expression(&self, children: &[JSXChild<'_>], index: usize) -> bool {
        index > 0
            && match &children[index - 1] {
                JSXChild::ExpressionContainer(container) => {
                    !matches!(container.expression, JSXExpression::EmptyExpression(_))
                }
                JSXChild::Element(element) => self.lowered_show(element).is_some(),
                _ => false,
            }
    }
}

/// Babel's `filterChildren` + `checkLength` count: children that render content.
fn significant_children(children: &[JSXChild<'_>]) -> usize {
    children
        .iter()
        .filter(|child| match child {
            JSXChild::Text(text) => {
                let raw = text.value.as_str();
                let filtered = matches!(raw.chars().next(), Some('\r' | '\n'))
                    && raw.chars().all(char::is_whitespace);
                !filtered
                    && (raw.chars().any(|c| !c.is_whitespace()) || raw.chars().all(|c| c == ' '))
            }
            JSXChild::ExpressionContainer(container) => {
                !matches!(container.expression, JSXExpression::EmptyExpression(_))
            }
            _ => true,
        })
        .count()
}

/// A function expression, through TypeScript wrappers and parentheses.
fn is_function_shaped(mut expression: &Expression<'_>) -> bool {
    loop {
        expression = match expression {
            Expression::TSAsExpression(cast) => &cast.expression,
            Expression::TSNonNullExpression(cast) => &cast.expression,
            Expression::TSSatisfiesExpression(cast) => &cast.expression,
            Expression::ParenthesizedExpression(paren) => &paren.expression,
            Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_) => {
                return true;
            }
            _ => return false,
        };
    }
}

/// Babel's `canChildSlotAllocateIds` for an expression: whether reading it can render nodes.
/// Only a value that is a primitive by its shape cannot.
pub(crate) fn renders_nodes(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::TSAsExpression(cast) => renders_nodes(&cast.expression),
        Expression::TSNonNullExpression(cast) => renders_nodes(&cast.expression),
        Expression::TSSatisfiesExpression(cast) => renders_nodes(&cast.expression),
        Expression::ParenthesizedExpression(paren) => renders_nodes(&paren.expression),
        Expression::ConditionalExpression(conditional) => {
            renders_nodes(&conditional.consequent) || renders_nodes(&conditional.alternate)
        }
        Expression::LogicalExpression(logical) => {
            renders_nodes(&logical.left) || renders_nodes(&logical.right)
        }
        Expression::SequenceExpression(sequence) => {
            sequence.expressions.last().is_some_and(renders_nodes)
        }
        Expression::AssignmentExpression(assignment) => renders_nodes(&assignment.right),
        Expression::ArrayExpression(array) => array.elements.iter().any(|element| match element {
            ArrayExpressionElement::SpreadElement(spread) => renders_nodes(&spread.argument),
            ArrayExpressionElement::Elision(_) => false,
            _ => element.as_expression().is_some_and(renders_nodes),
        }),
        Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::BigIntLiteral(_)
        | Expression::RegExpLiteral(_)
        | Expression::StringLiteral(_)
        | Expression::TemplateLiteral(_)
        | Expression::UnaryExpression(_)
        | Expression::BinaryExpression(_)
        | Expression::PrivateInExpression(_)
        | Expression::UpdateExpression(_) => false,
        _ => true,
    }
}

pub(crate) fn is_condition_shape(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::ConditionalExpression(_) | Expression::LogicalExpression(_)
    )
}

/// `{f()}` inserts `f` itself when the callee is neither a call nor a member access.
pub(crate) fn is_plain_zero_arg_call(expression: &Expression<'_>) -> bool {
    let Expression::CallExpression(call) = expression else {
        return false;
    };
    call.arguments.is_empty()
        && !matches!(
            call.callee,
            Expression::CallExpression(_)
                | Expression::StaticMemberExpression(_)
                | Expression::ComputedMemberExpression(_)
                | Expression::PrivateFieldExpression(_)
        )
}

/// Statically a boolean: comparisons, `in`, `instanceof` and `!` (Babel's
/// `isBooleanExpression`).
pub(crate) fn is_boolean_expression(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::BinaryExpression(binary) => matches!(
            binary.operator,
            BinaryOperator::Equality
                | BinaryOperator::Inequality
                | BinaryOperator::StrictEquality
                | BinaryOperator::StrictInequality
                | BinaryOperator::LessThan
                | BinaryOperator::LessEqualThan
                | BinaryOperator::GreaterThan
                | BinaryOperator::GreaterEqualThan
                | BinaryOperator::Instanceof
                | BinaryOperator::In
        ),
        Expression::UnaryExpression(unary) => unary.operator == UnaryOperator::LogicalNot,
        _ => false,
    }
}

impl<'a> Visit<'a> for FindJsx {
    fn visit_jsx_element(&mut self, _: &JSXElement<'a>) {
        self.0 = true;
    }
    fn visit_jsx_fragment(&mut self, _: &JSXFragment<'a>) {
        self.0 = true;
    }
}

impl<'a> Visit<'a> for Builder<'_, '_> {
    fn visit_ts_module_block(&mut self, block: &TSModuleBlock<'a>) {
        self.module_blocks
            .push(std::ptr::from_ref(&block.body).cast());
        oxc_ast_visit::walk::walk_ts_module_block(self, block);
        self.module_blocks.pop();
    }

    fn visit_statements(&mut self, statements: &oxc_allocator::Vec<'a, Statement<'a>>) {
        // The program's body and a TypeScript module block's, where imports and exports belong.
        let top = std::ptr::eq(statements, &self.program.body)
            || self
                .module_blocks
                .last()
                .is_some_and(|&block| std::ptr::eq(block, std::ptr::from_ref(statements).cast()));
        for statement in statements {
            if self.error.is_some() {
                return;
            }
            self.module_item = top;
            self.note_statement_sites(statement);
            self.visit_statement(statement);
        }
    }

    fn visit_statement(&mut self, statement: &Statement<'a>) {
        // Not JavaScript, but parsed, in another list or as a label's or a branch's body:
        // legacy reads an import's bindings as locals, and walks an export's declaration as a
        // statement of the list.
        if !std::mem::take(&mut self.module_item) && statement.is_module_declaration() {
            return self.fail(Unsupported::new(
                statement.span(),
                "module declaration outside the module top",
            ));
        }
        oxc_ast_visit::walk::walk_statement(self, statement);
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        // The transform lowers a class property's value on its own, and reaches JSX in its key
        // or decorators only after the class statement, out of source order.
        let elsewhere = contains_jsx(|find| {
            find.visit_property_key(&property.key);
            for decorator in &property.decorators {
                find.visit_decorator(decorator);
            }
        });
        if elsewhere {
            self.fail(Unsupported::new(
                property.span,
                "JSX in a class property key",
            ));
            return;
        }
        let Some(value) = &property.value else {
            return;
        };
        let site = match value {
            Expression::JSXElement(element) => Some((element.node_id(), false)),
            Expression::JSXFragment(fragment) => Some((fragment.node_id(), false)),
            // SSR leaves a block body for the deferred walk after the class statement.
            Expression::ArrowFunctionExpression(arrow) if !arrow.is_expression() => {
                if contains_jsx(|find| find.visit_arrow_function_expression(arrow)) {
                    self.plans.block_class_arrows = true;
                }
                None
            }
            // The DOM leaves any other expression body (a fragment included) for the deferred
            // walk after the class statement, which lowers its roots in place.
            Expression::ArrowFunctionExpression(arrow) => {
                if let Some(Expression::JSXFragment(fragment)) = arrow.get_expression() {
                    self.class_arrow_fragments.insert(fragment.node_id());
                }
                if !matches!(arrow.get_expression(), Some(Expression::JSXElement(_)))
                    && contains_jsx(|find| find.visit_arrow_function_expression(arrow))
                {
                    self.plans.deferred_class_arrows = true;
                }
                match arrow.get_expression() {
                    Some(Expression::JSXElement(element)) => Some((element.node_id(), true)),
                    _ => None,
                }
                .inspect(|_| {
                    if contains_jsx(|find| find.visit_formal_parameters(&arrow.params)) {
                        self.fail(Unsupported::new(
                            arrow.span,
                            "JSX in a class property arrow",
                        ));
                    }
                })
            }
            _ => None,
        };
        if let Some((node, arrow)) = site {
            if std::mem::replace(&mut self.class_field_root, true) {
                self.plans.lowered_after_error = true;
            }
            let property = property.node_id();
            self.sites.insert(
                node,
                if arrow {
                    RootSite::ArrowClassField { property }
                } else {
                    RootSite::ClassField { property }
                },
            );
        }
        self.visit_expression(value);
    }

    fn visit_class(&mut self, class: &Class<'a>) {
        // The transform reaches a class inside a root with the deferred walk, which lowers its
        // property values out of source order.
        if !self.stack.is_empty() && contains_jsx(|find| find.visit_class(class)) {
            return self.fail(Unsupported::new(class.span, "JSX in a class inside a root"));
        }
        oxc_ast_visit::walk::walk_class(self, class);
    }

    fn visit_function(&mut self, function: &Function<'a>, flags: oxc_syntax::scope::ScopeFlags) {
        self.functions += 1;
        oxc_ast_visit::walk::walk_function(self, function, flags);
        self.functions -= 1;
    }

    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        if self.error.is_none() {
            let plan = self.root_plan(element);
            // The universal transform captures a nested root's own `this` tag when it lowers the
            // root inline, in the middle of its parent.
            if self.options.universal
                && !self.stack.is_empty()
                && self.owns_this()
                && let Some(this) = tag_this(&element.opening_element.name)
            {
                self.plans
                    .this_tags
                    .insert(RootKey::Jsx(element.node_id()), this);
            }
            self.root(element.node_id(), element.span, plan);
            self.this_sites(RootKey::Jsx(element.node_id()), |sites| {
                sites.visit_jsx_element(element);
            });
            self.nested_roots(RootKey::Jsx(element.node_id()), |builder| {
                builder.element_expressions(element);
            });
        }
    }

    fn visit_jsx_fragment(&mut self, fragment: &JSXFragment<'a>) {
        if self.error.is_none() {
            let plan = self.fragment(fragment, false).map(PlanNode::Fragment);
            self.root(fragment.node_id(), fragment.span, plan);
            self.this_sites(RootKey::Jsx(fragment.node_id()), |sites| {
                sites.visit_jsx_fragment(fragment);
            });
            self.nested_roots(RootKey::Jsx(fragment.node_id()), |builder| {
                builder.children_expressions(&fragment.children);
            });
        }
    }
}

/// The `this` a tag is or is a member of.
pub(crate) fn tag_this(name: &JSXElementName<'_>) -> Option<NodeId> {
    fn object(object: &JSXMemberExpressionObject<'_>) -> Option<NodeId> {
        match object {
            JSXMemberExpressionObject::ThisExpression(this) => Some(this.node_id()),
            JSXMemberExpressionObject::MemberExpression(member) => object_of(member),
            JSXMemberExpressionObject::IdentifierReference(_) => None,
        }
    }
    fn object_of(member: &JSXMemberExpression<'_>) -> Option<NodeId> {
        object(&member.object)
    }
    match name {
        JSXElementName::ThisExpression(this) => Some(this.node_id()),
        JSXElementName::MemberExpression(member) => object_of(member),
        JSXElementName::Identifier(_)
        | JSXElementName::IdentifierReference(_)
        | JSXElementName::NamespacedName(_) => None,
    }
}
