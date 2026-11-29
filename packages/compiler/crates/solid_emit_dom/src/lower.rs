//! Lays out one template root: its markup, the positional walks to the nodes it touches, and the
//! operations that set it up, allocating names in the order legacy does.

use oxc_span::Span;
use solid_kernel::{Imports, Names};
use solid_plan::{
    AttrSlot, Confident, Element, Hole, InlineValue, Insert, InsertKind, PlanNode, Unsupported,
};

use crate::html::*;
use crate::{
    Declaration, DomEmitter, InsertCall, Label, Marker, Operation, Refusal, RootLayout, Shape,
    Walk, helper_rank,
};

/// Where an element sits, for closing-tag omission.
#[derive(Clone, Default)]
pub(crate) struct CloseContext {
    last_element: bool,
    to_be_closed: Option<Vec<String>>,
}

impl CloseContext {
    fn root() -> Self {
        Self {
            last_element: true,
            to_be_closed: None,
        }
    }
}

/// A template under construction: the markup, and the `validate` variant (attribute-free,
/// every non-void tag closed).
pub(crate) struct TemplateHtml {
    pub(crate) html: String,
    pub(crate) closed: String,
}

impl TemplateHtml {
    fn open(tag: &str) -> Self {
        Self {
            html: format!("<{tag}"),
            closed: format!("<{tag}"),
        }
    }

    fn push_both(&mut self, text: &str) {
        self.html.push_str(text);
        self.closed.push_str(text);
    }

    fn append(&mut self, other: TemplateHtml) {
        self.html.push_str(&other.html);
        self.closed.push_str(&other.closed);
    }
}

/// An attribute value as the DOM attribute planning moves it around.
enum PlanValue<'p> {
    None,
    Literal(String),
    Folded(&'p Confident),
}

struct PlannedAttribute<'p> {
    key: String,
    value: PlanValue<'p>,
}

/// The state of laying out one root.
pub(crate) struct Lowering<'e, 'o, 'n, 't> {
    emitter: &'e DomEmitter<'o>,
    names: &'n mut Names<'t>,
    imports: &'n mut Imports,
    source: &'e str,
    declarations: Vec<Declaration>,
    operations: Vec<Operation>,
    /// The last positional walk of the current parent, and its child index.
    last_walk: Option<(String, usize)>,
    /// A walk name a hole claimed as its marker, for the next template child to declare.
    pending_walk: Option<String>,
    /// How many leading children the current parent drops (`<pre>`'s line break).
    dropped: usize,
}

impl<'e, 'o, 'n, 't> Lowering<'e, 'o, 'n, 't> {
    pub(crate) fn new(
        emitter: &'e DomEmitter<'o>,
        names: &'n mut Names<'t>,
        imports: &'n mut Imports,
        source: &'e str,
    ) -> Self {
        Self {
            emitter,
            names,
            imports,
            source,
            declarations: Vec::new(),
            operations: Vec::new(),
            last_walk: None,
            pending_walk: None,
            dropped: 0,
        }
    }

    fn request(&mut self, helper: &str) {
        let module = self.emitter.options.module_name;
        self.imports
            .request(helper_rank(helper), module, helper, &format!("_${helper}"));
    }

    /// Lays out a template root; returns its layout and markup.
    pub(crate) fn root(
        mut self,
        element: &Element,
    ) -> Result<(RootLayout, TemplateHtml, Option<&'static str>), Refusal> {
        let tag = element.tag.as_str();
        let element_id = self.names.fresh("_el$");
        let wrapper = xml_wrapper(element);
        let skip_xmlns = wrapper.is_some() || tag == "svg" || tag == "math";
        let mut template = TemplateHtml::open(tag);
        if !self
            .emitter
            .attributes(element, skip_xmlns, true, &mut template.html)?
        {
            return Err(Unsupported::new(element.span, "runtime attribute").into());
        }
        self.element_operations(element, &element_id)?;
        template.push_both(">");
        if !is_void_element(tag) && tag != "noscript" {
            self.children(element, &element_id, &CloseContext::root(), &mut template)?;
        }
        if self.emitter.should_close(tag, &CloseContext::root()) {
            push_close(&mut template.html, tag);
        }
        if !is_void_element(tag) {
            push_close(&mut template.closed, tag);
        }
        if let Some(wrapper) = wrapper {
            template.html = format!("<{wrapper}>{}</{wrapper}>", template.html);
            template.closed = format!("<{wrapper}>{}</{wrapper}>", template.closed);
        }
        let declarations = prune_unused_walks(self.declarations, &self.operations);
        Ok((
            RootLayout {
                template: String::new(),
                element: element_id,
                declarations,
                operations: self.operations,
            },
            template,
            wrapper,
        ))
    }

    /// The creation-time operations of an element with static attributes: the element claim of
    /// an `a[href]`/`form[action]`, then the custom-element owner.
    fn element_operations(&mut self, element: &Element, element_id: &str) -> Result<(), Refusal> {
        if element.flags.claim_target {
            self.operations.push(Operation::ClaimElement {
                element: element_id.to_owned(),
            });
            self.request("claimElement");
        }
        if self.emitter.captures_owner(element) {
            self.operations.push(Operation::OwnerContext {
                element: element_id.to_owned(),
                span: element.span,
            });
            self.request("getOwner");
        }
        Ok(())
    }

    /// The children of an element with its own reference: template text and elements, the
    /// walks to the nodes that need one, and an `insert` per hole.
    fn children(
        &mut self,
        element: &Element,
        element_id: &str,
        context: &CloseContext,
        template: &mut TemplateHtml,
    ) -> Result<(), Refusal> {
        let saved_walk = self.last_walk.take();
        let saved_dropped = self.dropped;
        let result = self.children_inner(element, element_id, context, template);
        self.last_walk = saved_walk;
        self.dropped = saved_dropped;
        result
    }

    fn children_inner(
        &mut self,
        element: &Element,
        element_id: &str,
        context: &CloseContext,
        template: &mut TemplateHtml,
    ) -> Result<(), Refusal> {
        let emitter = self.emitter;
        let children = &element.children;
        let child_context = emitter.child_close_context(&element.tag, context);
        let last = find_last_element(children);
        // Two or more holes: each gets its own truthy marker (solidjs/solid#2830).
        let per_slot = slot_count(children) > 1;
        let dropped = leading_line_break(&element.tag, children, element)?;
        self.dropped = dropped;
        if dropped > 0 {
            template.push_both("\n");
        }
        let mut node_index = 0;
        let mut in_text_run = false;
        let mut index = dropped;
        while index < children.len() {
            match &children[index] {
                PlanNode::Text(text) => {
                    template.push_both(&escape_text(text));
                    if !in_text_run {
                        self.text_walk(children, index, element, element_id, &mut node_index);
                        in_text_run = true;
                    }
                }
                PlanNode::Insert(insert) if !insert.spread && insert.folded.is_some() => {
                    let text = insert
                        .folded
                        .clone()
                        .map(|v| v.into_text())
                        .unwrap_or_default();
                    template.push_both(&escape_text_value(&text));
                    if !in_text_run {
                        self.text_walk(children, index, element, element_id, &mut node_index);
                        in_text_run = true;
                    }
                }
                PlanNode::Insert(insert) if !insert.spread => {
                    in_text_run = false;
                    let end = run_end(children, index);
                    // One hole boxed by text shares a `<!>` placeholder.
                    let shared = (!per_slot
                        && has_static_text(&children[dropped..index])
                        && has_static_text(&children[end..]))
                    .then(|| {
                        template.push_both("<!>");
                        self.placeholder_walk(element, element_id, &mut node_index)
                    });
                    for run_index in index..end {
                        let PlanNode::Insert(insert) = &children[run_index] else {
                            unreachable!("a run holds holes only");
                        };
                        let marker = match &shared {
                            Some(name) => Some(Marker::Node(name.clone())),
                            None => self.slot_marker(
                                children,
                                run_index,
                                end,
                                per_slot,
                                element,
                                element_id,
                                &mut node_index,
                                template,
                            ),
                        };
                        self.insert(element, element_id, insert, marker);
                    }
                    index = end;
                    continue;
                }
                PlanNode::Insert(insert) => {
                    in_text_run = false;
                    let marker = self.slot_marker(
                        children,
                        index,
                        index + 1,
                        per_slot,
                        element,
                        element_id,
                        &mut node_index,
                        template,
                    );
                    self.insert(element, element_id, insert, marker);
                }
                PlanNode::Element(child) => {
                    in_text_run = false;
                    let child_context = CloseContext {
                        last_element: Some(index) == last,
                        to_be_closed: child_context.clone(),
                    };
                    if let Some(nested) = emitter.static_template(child, &child_context)? {
                        template.append(nested);
                        let claimed = self.pending_walk.take();
                        if claimed.is_some() || detect_expressions(emitter, children, index) {
                            let name = claimed.unwrap_or_else(|| self.names.fresh("_el$"));
                            let lookup = self.walk(child.span, element_id, node_index);
                            self.declarations.push(Declaration {
                                name: name.clone(),
                                span: element.span,
                                lookup,
                            });
                            self.last_walk = Some((name, node_index));
                            node_index += 1;
                        }
                    } else {
                        let child_id = self.dynamic_element(
                            child,
                            &child_context,
                            element_id,
                            node_index,
                            template,
                        )?;
                        self.last_walk = Some((child_id, node_index));
                        node_index += 1;
                    }
                }
                PlanNode::Component(_) | PlanNode::Fragment(_) | PlanNode::Foreign(_) => {
                    return Err(Unsupported::new(element.span, "component child").into());
                }
            }
            index += 1;
        }
        Ok(())
    }

    /// A text run's start gets a walk when a hole claimed it, or when anything at or after it
    /// compiles to an expression.
    fn text_walk(
        &mut self,
        children: &[PlanNode],
        index: usize,
        element: &Element,
        element_id: &str,
        node_index: &mut usize,
    ) {
        let claimed = self.pending_walk.take();
        if claimed.is_some() || detect_expressions(self.emitter, children, index) {
            let name = claimed.unwrap_or_else(|| self.names.fresh("_el$"));
            let lookup = self.walk(element.span, element_id, *node_index);
            self.declarations.push(Declaration {
                name: name.clone(),
                span: element.span,
                lookup,
            });
            self.last_walk = Some((name, *node_index));
            *node_index += 1;
        }
    }

    /// A positional walk: from the parent's last walk when there is one before `index`, else
    /// `parent.firstChild.nextSibling...`.
    fn walk(&self, span: Span, parent: &str, index: usize) -> Walk {
        match &self.last_walk {
            Some((name, walk_index)) if *walk_index < index => Walk {
                span,
                base: name.clone(),
                first_child: false,
                siblings: index - walk_index,
            },
            _ => Walk {
                span,
                base: parent.to_owned(),
                first_child: true,
                siblings: index,
            },
        }
    }

    /// A dedicated `<!>` placeholder's walk; the template text is the caller's.
    fn placeholder_walk(
        &mut self,
        element: &Element,
        element_id: &str,
        node_index: &mut usize,
    ) -> String {
        let name = self.names.fresh("_el$");
        let lookup = self.walk(element.span, element_id, *node_index);
        self.declarations.push(Declaration {
            name: name.clone(),
            span: element.span,
            lookup,
        });
        self.last_walk = Some((name.clone(), *node_index));
        *node_index += 1;
        name
    }

    /// The marker a hole inserts before.
    #[allow(clippy::too_many_arguments)]
    fn slot_marker(
        &mut self,
        children: &[PlanNode],
        index: usize,
        following: usize,
        per_slot: bool,
        element: &Element,
        element_id: &str,
        node_index: &mut usize,
        template: &mut TemplateHtml,
    ) -> Option<Marker> {
        if per_slot {
            if !self.boxed_by_text(children, index)
                && let Some(name) = self.claim_following_walk(children, index + 1)
            {
                return Some(Marker::Node(name));
            }
            template.push_both("<!>");
            return Some(Marker::Node(
                self.placeholder_walk(element, element_id, node_index),
            ));
        }
        // Between two texts the parser would merge them: a placeholder keeps them apart.
        if self.boxed_by_text(children, index) {
            template.push_both("<!>");
            return Some(Marker::Node(
                self.placeholder_walk(element, element_id, node_index),
            ));
        }
        if let Some(name) = self.claim_following_walk(children, following) {
            return Some(Marker::Node(name));
        }
        element.flags.several_children.then_some(Marker::Null)
    }

    /// The nearest template-contributing siblings on both sides are text: holes and
    /// components are transparent, an element is not.
    fn boxed_by_text(&self, children: &[PlanNode], index: usize) -> bool {
        nearest_is_text(children[self.dropped..index].iter().rev())
            && nearest_is_text(children[index + 1..].iter())
    }

    /// The following template node's walk name, when it will get one: allocated now and parked
    /// for the node to declare.
    fn claim_following_walk(&mut self, children: &[PlanNode], start: usize) -> Option<String> {
        let (position, child) = children.iter().enumerate().nth(start)?;
        let template_node = match child {
            PlanNode::Text(_) | PlanNode::Element(_) => true,
            PlanNode::Insert(insert) => !insert.spread && insert.folded.is_some(),
            PlanNode::Component(_) | PlanNode::Fragment(_) | PlanNode::Foreign(_) => false,
        };
        if !template_node || !detect_expressions(self.emitter, children, position) {
            return None;
        }
        let name = self.names.fresh("_el$");
        self.pending_walk = Some(name.clone());
        Some(name)
    }

    /// `insert(parent, value, marker)` for one hole.
    fn insert(
        &mut self,
        element: &Element,
        element_id: &str,
        insert: &Insert,
        marker: Option<Marker>,
    ) {
        self.request("insert");
        let options = self.emitter.options;
        let shape = match &insert.hole {
            Hole::Raw => Shape::Raw,
            Hole::Thunk => Shape::Thunk,
            Hole::Callee => Shape::Callee,
            Hole::Condition(condition) => {
                if let Some(memo) = options.memo_wrapper {
                    self.imports.request(
                        helper_rank("memo"),
                        options.module_name,
                        memo,
                        &format!("_${memo}"),
                    );
                }
                let memoized = condition.memoizes().then(|| self.names.fresh("_c$"));
                Shape::Condition {
                    condition: condition.clone(),
                    memoized,
                }
            }
        };
        let accessor = insert.kind == InsertKind::Dynamic || insert.function;
        let label = (options.binding_names && accessor).then(|| Label {
            name: format!("{}.children", element.tag),
            loc: options.location_base.map(|base| {
                let (line, column) =
                    solid_kernel::location::line_column(self.source, insert.span.start);
                format!("{base}:{line}:{}", column + 1)
            }),
        });
        let solid_plan::PlanExpr::Source(value) = &insert.value else {
            unreachable!("holes come from source");
        };
        self.operations.push(Operation::Insert(InsertCall {
            span: element.span,
            parent: element_id.to_owned(),
            value: *value,
            value_span: insert.span,
            shape,
            marker,
            label,
        }));
    }

    /// A nested element that needs its own reference: its walk, its operations and its
    /// children's.
    fn dynamic_element(
        &mut self,
        element: &Element,
        context: &CloseContext,
        parent_id: &str,
        node_index: usize,
        parent: &mut TemplateHtml,
    ) -> Result<String, Refusal> {
        let tag = element.tag.as_str();
        let element_id = self
            .pending_walk
            .take()
            .unwrap_or_else(|| self.names.fresh("_el$"));
        let position = self.declarations.len();
        let mut template = TemplateHtml::open(tag);
        if !self
            .emitter
            .attributes(element, false, true, &mut template.html)?
        {
            return Err(Unsupported::new(element.span, "runtime attribute").into());
        }
        if element.flags.claim_target || self.emitter.captures_owner(element) {
            return Err(Unsupported::new(element.span, "nested element reference").into());
        }
        template.push_both(">");
        if tag != "noscript" {
            self.children(element, &element_id, context, &mut template)?;
        }
        if self.emitter.should_close(tag, context) {
            push_close(&mut template.html, tag);
        }
        if !is_void_element(tag) {
            push_close(&mut template.closed, tag);
        }
        parent.append(template);
        let lookup = self.walk(element.span, parent_id, node_index);
        self.declarations.insert(
            position,
            Declaration {
                name: element_id.clone(),
                span: element.span,
                lookup,
            },
        );
        Ok(element_id)
    }
}

/// Holes, components and spread children: the children that compile to `insert` calls.
fn slot_count(children: &[PlanNode]) -> usize {
    children
        .iter()
        .filter(|child| match child {
            PlanNode::Insert(insert) => insert.spread || insert.folded.is_none(),
            PlanNode::Component(_) => true,
            PlanNode::Text(_)
            | PlanNode::Element(_)
            | PlanNode::Fragment(_)
            | PlanNode::Foreign(_) => false,
        })
        .count()
}

/// The last child that ends the template content: text, a folded value or a native element. With
/// two or more holes a trailing hole appends its own `<!>`, so nothing before it is last.
fn find_last_element(children: &[PlanNode]) -> Option<usize> {
    let per_slot = slot_count(children) > 1;
    for (index, child) in children.iter().enumerate().rev() {
        let qualifies = match child {
            PlanNode::Text(_) | PlanNode::Element(_) => true,
            PlanNode::Insert(insert) => !insert.spread && insert.folded.is_some(),
            PlanNode::Component(_) | PlanNode::Fragment(_) | PlanNode::Foreign(_) => false,
        };
        if qualifies {
            return Some(index);
        }
        if per_slot {
            return None;
        }
    }
    None
}

/// The end of the run of adjacent holes starting at `start`: written next to each other, none a
/// literal.
fn run_end(children: &[PlanNode], start: usize) -> usize {
    let mut index = start + 1;
    while let Some(PlanNode::Insert(insert)) = children.get(index) {
        if insert.spread || insert.literal || !insert.follows_expression {
            break;
        }
        index += 1;
    }
    index
}

/// Text or a literal anywhere in `children`.
fn has_static_text(children: &[PlanNode]) -> bool {
    children.iter().any(|child| match child {
        PlanNode::Text(_) => true,
        PlanNode::Insert(insert) => !insert.spread && insert.literal,
        PlanNode::Element(_)
        | PlanNode::Component(_)
        | PlanNode::Fragment(_)
        | PlanNode::Foreign(_) => false,
    })
}

fn nearest_is_text<'p>(children: impl Iterator<Item = &'p PlanNode>) -> bool {
    for child in children {
        match child {
            PlanNode::Text(_) => return true,
            PlanNode::Insert(insert) if !insert.spread && insert.folded.is_some() => return true,
            PlanNode::Element(_) => return false,
            PlanNode::Insert(_)
            | PlanNode::Component(_)
            | PlanNode::Fragment(_)
            | PlanNode::Foreign(_) => {}
        }
    }
    false
}

/// Babel's `detectExpressions`: whether the child at `index` needs a positional reference,
/// because the sibling before it is a hole or a component, or anything at or after it compiles
/// to an expression.
fn detect_expressions(emitter: &DomEmitter<'_>, children: &[PlanNode], index: usize) -> bool {
    if index > 0 {
        match &children[index - 1] {
            PlanNode::Insert(insert) if !insert.spread && insert.folded.is_none() => return true,
            PlanNode::Component(_) => return true,
            PlanNode::Insert(_)
            | PlanNode::Text(_)
            | PlanNode::Element(_)
            | PlanNode::Fragment(_)
            | PlanNode::Foreign(_) => {}
        }
    }
    children[index..].iter().any(|child| match child {
        PlanNode::Insert(insert) => !insert.spread && insert.folded.is_none(),
        PlanNode::Component(_) => true,
        PlanNode::Element(element) => {
            emitter.captures_owner(element)
                || element.flags.claim_target
                || element.flags.expression_attrs
                || (!element.children.is_empty()
                    && detect_expressions(emitter, &element.children, 0))
        }
        PlanNode::Text(_) | PlanNode::Fragment(_) | PlanNode::Foreign(_) => false,
    })
}

/// Drops `var _el$N = _el$M.firstChild` / `.nextSibling` walks nothing reads (from the last
/// back, so a walk that only fed a dropped one goes too). Longer walks always stay.
fn prune_unused_walks(
    declarations: Vec<Declaration>,
    operations: &[Operation],
) -> Vec<Declaration> {
    let mut read: Vec<&str> = Vec::new();
    for operation in operations {
        match operation {
            Operation::ClaimElement { element } | Operation::OwnerContext { element, .. } => {
                read.push(element)
            }
            Operation::Insert(call) => {
                read.push(&call.parent);
                if let Some(Marker::Node(name)) = &call.marker {
                    read.push(name);
                }
            }
        }
    }
    let mut read: Vec<String> = read.into_iter().map(str::to_owned).collect();
    let mut kept = Vec::with_capacity(declarations.len());
    for declaration in declarations.into_iter().rev() {
        let single_hop =
            usize::from(declaration.lookup.first_child) + declaration.lookup.siblings == 1;
        if single_hop && !read.contains(&declaration.name) {
            continue;
        }
        read.push(declaration.lookup.base.clone());
        kept.push(declaration);
    }
    kept.reverse();
    kept
}

impl DomEmitter<'_> {
    /// Whether the element gets its owner context at creation (custom elements, customized
    /// built-ins and slots).
    pub(crate) fn captures_owner(&self, element: &Element) -> bool {
        self.options.context_to_custom_elements
            && (element.tag == "slot" || element.flags.custom_element)
    }

    /// A nested element inlined into its parent's template, or `None` when it needs its own
    /// reference.
    fn static_template(
        &self,
        element: &Element,
        context: &CloseContext,
    ) -> Result<Option<TemplateHtml>, Refusal> {
        let tag = element.tag.as_str();
        if element.flags.claim_target || self.captures_owner(element) {
            return Ok(None);
        }
        let mut template = TemplateHtml::open(tag);
        if !self.attributes(element, false, false, &mut template.html)? {
            return Ok(None);
        }
        template.push_both(">");
        if tag != "noscript" {
            let child_context = self.child_close_context(tag, context);
            let children = &element.children;
            let last = find_last_element(children);
            let dropped = leading_line_break(tag, children, element)?;
            if dropped > 0 {
                template.push_both("\n");
            }
            for (index, child) in children.iter().enumerate().skip(dropped) {
                match child {
                    PlanNode::Text(text) => template.push_both(&escape_text(text)),
                    PlanNode::Insert(insert) if !insert.spread => {
                        let Some(value) = &insert.folded else {
                            return Ok(None);
                        };
                        template.push_both(&escape_text_value(&value.clone().into_text()));
                    }
                    PlanNode::Element(child) => {
                        let Some(nested) = self.static_template(
                            child,
                            &CloseContext {
                                last_element: Some(index) == last,
                                to_be_closed: child_context.clone(),
                            },
                        )?
                        else {
                            return Ok(None);
                        };
                        template.append(nested);
                    }
                    PlanNode::Insert(_)
                    | PlanNode::Component(_)
                    | PlanNode::Fragment(_)
                    | PlanNode::Foreign(_) => return Ok(None),
                }
            }
        }
        if self.should_close(tag, context) {
            push_close(&mut template.html, tag);
        }
        if !is_void_element(tag) {
            push_close(&mut template.closed, tag);
        }
        Ok(Some(template))
    }

    /// Writes an element's attributes into its markup: the DOM attribute planning (special-case
    /// properties, `$key`, `xmlns` on namespace roots, dedupe, static style merging), then each
    /// attribute's disposition. `false` when one would be written at runtime.
    fn attributes(
        &self,
        element: &Element,
        skip_xmlns: bool,
        drops_text_content: bool,
        html: &mut String,
    ) -> Result<bool, Refusal> {
        let mut plans = Vec::with_capacity(element.attrs.len());
        for slot in &element.attrs {
            let (name, value) = match slot {
                AttrSlot::Inline { name, value, .. } => (name, value),
                AttrSlot::Write { .. } | AttrSlot::Event { .. } | AttrSlot::Ref(_) => {
                    return Ok(false);
                }
            };
            // `$key` is server markup identity; client-owned DOM drops it.
            if name == "$key" || (skip_xmlns && name == "xmlns") {
                continue;
            }
            plans.push(PlannedAttribute {
                key: name.clone(),
                value: match value {
                    InlineValue::Bare => PlanValue::None,
                    InlineValue::Text(text) => PlanValue::Literal(text.clone()),
                    InlineValue::Folded(folded) => PlanValue::Folded(folded),
                },
            });
        }
        if !special_case_properties(&element.tag, &mut plans) {
            return Ok(false);
        }
        dedupe(&mut plans);
        if plans.iter().any(|plan| plan.key == "style") {
            if !self.options.inline_styles {
                return Ok(false);
            }
            merge_static_styles(&mut plans);
        }
        let has_children = element.flags.has_jsx_children;
        let mut pending = Vec::with_capacity(plans.len());
        for plan in &plans {
            // Explicit JSX children win over `textContent` on an element with a reference.
            if drops_text_content && has_children && plan.key == "textContent" {
                continue;
            }
            let reserved = plan.key.starts_with("prop:");
            let runtime = reserved
                || is_child_property(&plan.key)
                || (element.tag == "select" && plan.key == "value");
            let value = match &plan.value {
                PlanValue::None if !reserved => None,
                PlanValue::Literal(text) if !runtime => Some(text.clone()),
                PlanValue::Folded(Confident::Bool(true)) if !reserved => None,
                PlanValue::Folded(Confident::Bool(false)) if !reserved => continue,
                PlanValue::Folded(Confident::Str(text)) if !runtime => Some(text.clone()),
                PlanValue::Folded(Confident::Num(value)) if !runtime => {
                    Some(solid_semantic::static_value::format_number(*value))
                }
                PlanValue::None | PlanValue::Literal(_) | PlanValue::Folded(_) => return Ok(false),
            };
            pending.push((&plan.key, value));
        }
        for (key, value) in pending {
            match value {
                None => append_bare_attribute(html, key, self.options.omit_attribute_spacing),
                Some(value) => append_attribute(
                    html,
                    key,
                    &value,
                    self.options.omit_quotes,
                    self.options.omit_attribute_spacing,
                ),
            }
        }
        Ok(true)
    }

    fn should_close(&self, tag: &str, context: &CloseContext) -> bool {
        if is_void_element(tag) {
            return false;
        }
        !context.last_element
            || !self.options.omit_last_closing_tag
            || context.to_be_closed.as_ref().is_some_and(|to_be_closed| {
                !self.options.omit_nested_closing_tags
                    || to_be_closed
                        .iter()
                        .any(|candidate| candidate == tag || candidate == "*")
            })
    }

    /// The closing context an element's children inherit.
    fn child_close_context(&self, tag: &str, context: &CloseContext) -> Option<Vec<String>> {
        if !self.should_close(tag, context) {
            return context.to_be_closed.clone().map(|mut to_be_closed| {
                if is_integration_point(tag) {
                    push_unique(&mut to_be_closed, "*");
                }
                to_be_closed
            });
        }
        if !self.options.omit_nested_closing_tags {
            return Some(Vec::new());
        }
        let mut to_be_closed = context.to_be_closed.clone().unwrap_or_else(|| {
            ALWAYS_CLOSE_ELEMENTS
                .iter()
                .map(|name| (*name).to_owned())
                .collect()
        });
        to_be_closed.retain(|name| name != "*");
        push_unique(&mut to_be_closed, tag);
        if tag == "form" || is_integration_point(tag) {
            push_unique(&mut to_be_closed, "*");
        }
        if tag == "li" {
            push_unique(&mut to_be_closed, "ol");
            push_unique(&mut to_be_closed, "ul");
        }
        if !BLOCK_ELEMENTS.contains(&tag) {
            for element in BLOCK_ELEMENTS {
                push_unique(&mut to_be_closed, element);
            }
        }
        Some(to_be_closed)
    }
}

fn push_unique(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|existing| existing == value) {
        values.push(value.to_owned());
    }
}

fn push_close(html: &mut String, tag: &str) {
    html.push_str("</");
    html.push_str(tag);
    html.push('>');
}

/// How many leading children a `<pre>` or `<listing>` drops: a leading run of text that is
/// exactly one line break, which the HTML parser would eat (the template writes `\n` instead).
fn leading_line_break(
    tag: &str,
    children: &[PlanNode],
    element: &Element,
) -> Result<usize, Refusal> {
    if !matches!(tag, "pre" | "listing") {
        return Ok(0);
    }
    let mut html = String::new();
    let mut count = 0;
    for child in children {
        match child {
            PlanNode::Text(text) => html.push_str(text),
            PlanNode::Insert(insert) if !insert.spread && insert.folded.is_some() => {
                let text = insert
                    .folded
                    .clone()
                    .map(|v| v.into_text())
                    .unwrap_or_default();
                html.push_str(&escape_text_value(&text));
            }
            PlanNode::Insert(_)
            | PlanNode::Element(_)
            | PlanNode::Component(_)
            | PlanNode::Fragment(_)
            | PlanNode::Foreign(_) => break,
        }
        count += 1;
    }
    let html = html.replace("\r\n", "\n").replace('\r', "\n");
    if html.contains('&') {
        // Deciding needs the HTML entity table.
        return Err(Unsupported::new(element.span, "entity in a leading pre line").into());
    }
    Ok(if html == "\n" { count } else { 0 })
}

/// The DOM attribute planning's special case for stateful properties (`input.value`,
/// `video.muted`, ...): a literal default stays an attribute, renamed from its `default` form.
/// `false` when it would become a `prop:` write or textarea content.
fn special_case_properties(tag: &str, plans: &mut [PlannedAttribute<'_>]) -> bool {
    let upper = tag.to_ascii_uppercase();
    let properties: &[&str] = match upper.as_str() {
        "INPUT" => &["value", "defaultValue", "checked", "defaultChecked"],
        "SELECT" => &["value"],
        "OPTION" => &["value", "selected", "defaultSelected"],
        "TEXTAREA" => &["value", "defaultValue"],
        "VIDEO" | "AUDIO" => &["muted", "defaultMuted"],
        _ => return true,
    };
    let present: Vec<(&str, usize)> = properties
        .iter()
        .filter_map(|property| {
            plans
                .iter()
                .position(|plan| plan.key == *property)
                .map(|index| (*property, index))
        })
        .collect();
    for &(property, index) in &present {
        let default_key = format!("default{}{}", property[..1].to_uppercase(), &property[1..]);
        let is_default =
            property.contains("default") || !present.iter().any(|(other, _)| *other == default_key);
        let attribute = property.replace("default", "").to_lowercase();
        if !is_default || (upper == "TEXTAREA" && attribute == "value") {
            return false;
        }
        if property != attribute {
            plans[index].key = attribute;
        }
    }
    true
}

/// The last attribute of a name wins (`ref` may repeat).
fn dedupe(plans: &mut Vec<PlannedAttribute<'_>>) {
    let mut seen: Vec<String> = Vec::new();
    let mut kept = Vec::with_capacity(plans.len());
    for plan in plans.drain(..).rev() {
        if plan.key == "ref" || !seen.contains(&plan.key) {
            seen.push(plan.key.clone());
            kept.push(plan);
        }
    }
    kept.reverse();
    *plans = kept;
}

/// String `style` attributes merge into one, appended last; a folded style stays in place.
fn merge_static_styles(plans: &mut Vec<PlannedAttribute<'_>>) {
    let mut inlined = String::new();
    plans.retain(|plan| {
        if plan.key != "style" {
            return true;
        }
        let PlanValue::Literal(text) = &plan.value else {
            return true;
        };
        inlined.push_str(text.trim_end_matches(';'));
        inlined.push(';');
        false
    });
    if !inlined.is_empty() {
        plans.push(PlannedAttribute {
            key: "style".to_owned(),
            value: PlanValue::Literal(inlined.trim_end_matches(';').to_owned()),
        });
    }
}

/// The owner tag a template-root SVG or MathML element is parsed under, by tag or `xmlns`.
fn xml_wrapper(element: &Element) -> Option<&'static str> {
    let tag = element.tag.as_str();
    if tag == "svg" || tag == "math" {
        return None;
    }
    let xmlns = element.xmlns.as_deref();
    if is_svg_element(tag) || xmlns == Some("http://www.w3.org/2000/svg") {
        return Some("svg");
    }
    if is_mathml_element(tag) || xmlns == Some("http://www.w3.org/1998/Math/MathML") {
        return Some("math");
    }
    None
}

/// Whether the template must be cloned with `importNode`: a custom element, customized
/// built-in or lazy-loading media anywhere in it.
pub(crate) fn needs_import_node(element: &Element) -> bool {
    element.flags.custom_element
        || element.flags.lazy_media
        || element.children.iter().any(|child| match child {
            PlanNode::Element(child) => needs_import_node(child),
            PlanNode::Text(_)
            | PlanNode::Insert(_)
            | PlanNode::Component(_)
            | PlanNode::Fragment(_)
            | PlanNode::Foreign(_) => false,
        })
}
