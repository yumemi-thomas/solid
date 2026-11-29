//! The DOM output mode: each native root becomes a cloned `template()` and the code that sets
//! it up.
//!
//! Emission has two steps, so nothing changes the tree before every root is known to be
//! supported:
//!
//! 1. [`DomEmitter::layout`] decides each root's output in emit order: its template HTML (the
//!    templates registered and deduplicated as they are met), its `_el$` names, its setup
//!    operations and the helpers it imports, with one shared [`Names`] and [`Imports`]. It
//!    answers [`Refusal::Unsupported`] for anything outside the implemented subset, and
//!    [`Refusal::Error`] for a template a browser would parse differently (`validate`).
//! 2. The `build_*` functions turn a layout into nodes for the `jsx` pass to splice.
//!
//! Implemented: native roots whose content is static (see `solid_plan::build`), every site a
//! root can sit in, closing-tag omission, the SVG/MathML wrapper and `importNode` flags, and the
//! two creation-time operations static content can need: the custom-element owner and the
//! element claim of an `a[href]`/`form[action]` root.

#![deny(clippy::wildcard_enum_match_arm)]

use oxc_allocator::{Box as ArenaBox, Vec as ArenaVec};
use oxc_ast::ast::*;
use oxc_ast::builder::AstBuilder;
use oxc_span::{SPAN, Span};
use oxc_str::{Ident, Str};
use rustc_hash::FxHashMap;
use solid_kernel::{Diagnostic, Imports, Names};
use solid_plan::{
    AttrSlot, Confident, Element, EmitOrder, InlineValue, NestedOrder, Phase, PlanExpr, PlanNode,
    Plans, Root, RootKey, Unsupported,
};

mod html;
mod validate;

use html::*;

pub struct DomOptions<'o> {
    pub module_name: &'o str,
    pub hydratable: bool,
    pub context_to_custom_elements: bool,
    pub omit_quotes: bool,
    pub omit_attribute_spacing: bool,
    pub inline_styles: bool,
    pub omit_nested_closing_tags: bool,
    pub omit_last_closing_tag: bool,
    pub validate: bool,
}

/// Why the DOM emitter does not produce output for a module.
#[derive(Debug)]
pub enum Refusal {
    Unsupported(Unsupported),
    /// The compile error legacy reports.
    Error(Diagnostic),
}

impl From<Unsupported> for Refusal {
    fn from(unsupported: Unsupported) -> Self {
        Refusal::Unsupported(unsupported)
    }
}

/// The helpers in the order their imports print, fixed by the transform rather than by use.
const HELPERS: &[&str] = &[
    "template",
    "getNextElement",
    "getNextMarker",
    "getNextMatch",
    "getFirstChild",
    "getNextSibling",
    "getOwner",
    "insert",
    "scope",
    "memo",
    "createComponent",
    "spread",
    "mergeProps",
    "applyRef",
    "ref",
    "style",
    "setStyleProperty",
    "readShallow",
    "className",
    "effect",
    "setAttribute",
    "setAttributeNS",
    "claimElement",
    "setProperty",
    "setStatefulProperty",
    "heldRead",
    "addEvent",
    "strictHandler",
    "delegateEvents",
    "runHydrationEvents",
];

fn helper_rank(name: &str) -> u32 {
    HELPERS
        .iter()
        .position(|helper| *helper == name)
        .expect("a known helper") as u32
}

/// A registered template.
#[derive(Debug)]
pub struct Template {
    pub name: String,
    pub html: String,
    /// The same markup without attributes and with every non-void tag closed: what `validate`
    /// checks.
    pub closed: String,
    /// `template()`'s second argument: 1 clones with `importNode`, 2 parses an SVG/MathML
    /// fragment.
    pub flag: Option<u8>,
    /// The first registration's root, for the error location.
    pub span: Span,
}

/// A creation-time statement of a root's setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    /// `_$claimElement(_el$)`.
    ClaimElement,
    /// `_el$._$owner = _$getOwner()`.
    OwnerContext,
}

/// What one root emits.
#[derive(Debug)]
pub struct RootLayout {
    /// The `_tmpl$` the root clones.
    pub template: String,
    /// The root element's `_el$`, allocated for every native root.
    pub element: String,
    pub operations: Vec<Operation>,
}

impl RootLayout {
    /// Whether the root needs setup statements, or is just its template call.
    pub fn has_setup(&self) -> bool {
        !self.operations.is_empty()
    }
}

#[derive(Debug, Default)]
pub struct Layout {
    pub roots: FxHashMap<RootKey, RootLayout>,
    pub templates: Vec<Template>,
}

pub struct DomEmitter<'o> {
    pub options: &'o DomOptions<'o>,
}

impl NestedOrder for DomEmitter<'_> {
    fn nested_order(&self, root: &Root, _plans: &Plans) -> Vec<(RootKey, Phase)> {
        // No implemented root holds an expression, so none has nested roots yet.
        root.nested
            .iter()
            .map(|&key| (key, Phase::Statement))
            .collect()
    }
}

/// Where an element sits, for closing-tag omission.
#[derive(Clone, Default)]
struct CloseContext {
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

/// A template under construction: the markup, and the `validate` variant.
struct TemplateHtml {
    html: String,
    closed: String,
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

impl<'o> DomEmitter<'o> {
    pub fn new(options: &'o DomOptions<'o>) -> Self {
        Self { options }
    }

    /// Lays out every root in `order`, then validates the templates in registration order.
    pub fn layout(
        &self,
        plans: &Plans,
        order: &EmitOrder,
        names: &mut Names<'_>,
        imports: &mut Imports,
        source: &str,
    ) -> Result<Layout, Refusal> {
        if self.options.hydratable {
            return Err(Unsupported::new(SPAN, "hydratable output").into());
        }
        let mut layout = Layout::default();
        for &key in &order.0 {
            let root = plans.root(key);
            let laid_out = self.layout_root(root, names, imports, &mut layout.templates)?;
            layout.roots.insert(key, laid_out);
        }
        if self.options.validate {
            for template in &layout.templates {
                if let Some(invalid) = validate::is_invalid_markup(&template.closed) {
                    let (line, column) = line_and_column(source, template.span.start);
                    return Err(Refusal::Error(Diagnostic::error(
                        "solid/invalid-markup",
                        template.span,
                        format!(
                            "The HTML provided is malformed and will yield unexpected output when evaluated by a browser. ({line}:{column})\n\
                             User HTML:\n {}\n\
                             Browser HTML:\n {}\n\
                             Original HTML:\n {}",
                            invalid.html, invalid.browser, template.closed
                        ),
                    )));
                }
            }
        }
        Ok(layout)
    }

    fn layout_root(
        &self,
        root: &Root,
        names: &mut Names<'_>,
        imports: &mut Imports,
        templates: &mut Vec<Template>,
    ) -> Result<RootLayout, Refusal> {
        let element = match &root.node {
            PlanNode::Element(element) => element,
            PlanNode::Component(_)
            | PlanNode::Text(_)
            | PlanNode::Insert(_)
            | PlanNode::Fragment(_)
            | PlanNode::Foreign(_) => {
                return Err(Unsupported::new(root.span, "non-element root").into());
            }
        };
        let tag = element.tag.as_str();
        let element_id = names.fresh("_el$");
        let wrapper = xml_wrapper(element);
        let skip_xmlns = wrapper.is_some() || tag == "svg" || tag == "math";

        let mut template = TemplateHtml::open(tag);
        let mut operations = Vec::new();
        self.attributes(element, skip_xmlns, true, &mut template.html)?;
        if element.flags.claim_target {
            operations.push(Operation::ClaimElement);
            imports.request(
                helper_rank("claimElement"),
                self.options.module_name,
                "claimElement",
                "_$claimElement",
            );
        }
        if self.captures_owner(element) {
            operations.push(Operation::OwnerContext);
            imports.request(
                helper_rank("getOwner"),
                self.options.module_name,
                "getOwner",
                "_$getOwner",
            );
        }
        template.push_both(">");
        if !is_void_element(tag) && tag != "noscript" {
            self.root_children(element, names, &mut template)?;
        }
        if self.should_close(tag, &CloseContext::root()) {
            push_close(&mut template.html, tag);
        }
        if !is_void_element(tag) {
            push_close(&mut template.closed, tag);
        }
        if let Some(wrapper) = wrapper {
            template.html = format!("<{wrapper}>{}</{wrapper}>", template.html);
            template.closed = format!("<{wrapper}>{}</{wrapper}>", template.closed);
        }
        let flag = if wrapper.is_some() {
            Some(2)
        } else if needs_import_node(element) {
            Some(1)
        } else {
            None
        };
        imports.request(
            helper_rank("template"),
            self.options.module_name,
            "template",
            "_$template",
        );
        let template = register(templates, names, template, flag, root.span);
        Ok(RootLayout {
            template,
            element: element_id,
            operations,
        })
    }

    /// Whether the element gets its owner context at creation (custom elements, customized
    /// built-ins and slots).
    fn captures_owner(&self, element: &Element) -> bool {
        self.options.context_to_custom_elements
            && (element.tag == "slot" || element.flags.custom_element)
    }

    /// The children of a template root. A child needs a positional `_el$` when anything at or
    /// after it compiles to an expression; static content only allocates the name (the walk is
    /// pruned), but the number is spent.
    fn root_children(
        &self,
        element: &Element,
        names: &mut Names<'_>,
        template: &mut TemplateHtml,
    ) -> Result<(), Refusal> {
        let context = CloseContext::root();
        let child_context = self.child_close_context(&element.tag, &context);
        let children = &element.children;
        let last = children.len().checked_sub(1);
        let dropped = leading_line_break(&element.tag, children, element)?;
        if dropped > 0 {
            template.push_both("\n");
        }
        let mut in_text_run = false;
        for (index, child) in children.iter().enumerate().skip(dropped) {
            let needs_id = || self.detect_expressions(&children[index..]);
            match child {
                PlanNode::Text(text) => {
                    template.push_both(&escape_text(text));
                    if !in_text_run {
                        if needs_id() {
                            names.fresh("_el$");
                        }
                        in_text_run = true;
                    }
                }
                PlanNode::Insert(insert) => {
                    template.push_both(&escape_text_value(&static_text(&insert.value, element)?));
                    if !in_text_run {
                        if needs_id() {
                            names.fresh("_el$");
                        }
                        in_text_run = true;
                    }
                }
                PlanNode::Element(child) => {
                    in_text_run = false;
                    let nested = self.static_element(
                        child,
                        &CloseContext {
                            last_element: Some(index) == last,
                            to_be_closed: child_context.clone(),
                        },
                    )?;
                    template.append(nested);
                    if needs_id() {
                        names.fresh("_el$");
                    }
                }
                PlanNode::Component(_) | PlanNode::Fragment(_) | PlanNode::Foreign(_) => {
                    return Err(Unsupported::new(element.span, "dynamic child").into());
                }
            }
        }
        Ok(())
    }

    /// Babel's `detectExpressions` over the children from a position on, for content that has
    /// no dynamic holes or components: an element that needs an element reference (owner
    /// context, claim) or has an expression attribute, at any depth.
    fn detect_expressions(&self, children: &[PlanNode]) -> bool {
        children.iter().any(|child| match child {
            PlanNode::Element(element) => {
                self.captures_owner(element)
                    || element.flags.claim_target
                    || element.flags.expression_attrs
                    || self.detect_expressions(&element.children)
            }
            PlanNode::Text(_)
            | PlanNode::Insert(_)
            | PlanNode::Component(_)
            | PlanNode::Fragment(_)
            | PlanNode::Foreign(_) => false,
        })
    }

    /// A nested element inlined into its root's template.
    fn static_element(
        &self,
        element: &Element,
        context: &CloseContext,
    ) -> Result<TemplateHtml, Refusal> {
        let tag = element.tag.as_str();
        if element.flags.claim_target || self.captures_owner(element) {
            return Err(Unsupported::new(element.span, "nested element reference").into());
        }
        let mut template = TemplateHtml::open(tag);
        self.attributes(element, false, false, &mut template.html)?;
        template.push_both(">");
        if tag != "noscript" {
            let child_context = self.child_close_context(tag, context);
            let children = &element.children;
            let last = children.len().checked_sub(1);
            let dropped = leading_line_break(tag, children, element)?;
            if dropped > 0 {
                template.push_both("\n");
            }
            for (index, child) in children.iter().enumerate().skip(dropped) {
                match child {
                    PlanNode::Text(text) => template.push_both(&escape_text(text)),
                    PlanNode::Insert(insert) => template
                        .push_both(&escape_text_value(&static_text(&insert.value, element)?)),
                    PlanNode::Element(child) => {
                        let nested = self.static_element(
                            child,
                            &CloseContext {
                                last_element: Some(index) == last,
                                to_be_closed: child_context.clone(),
                            },
                        )?;
                        template.append(nested);
                    }
                    PlanNode::Component(_) | PlanNode::Fragment(_) | PlanNode::Foreign(_) => {
                        return Err(Unsupported::new(element.span, "dynamic child").into());
                    }
                }
            }
        }
        if self.should_close(tag, context) {
            push_close(&mut template.html, tag);
        }
        if !is_void_element(tag) {
            push_close(&mut template.closed, tag);
        }
        Ok(template)
    }

    /// Writes an element's attributes into its markup: the DOM attribute planning (special-case
    /// properties, `$key`, `xmlns` on namespace roots, dedupe, static style merging), then each
    /// attribute's disposition. Anything that would be written at runtime is unsupported.
    fn attributes(
        &self,
        element: &Element,
        skip_xmlns: bool,
        root: bool,
        html: &mut String,
    ) -> Result<(), Refusal> {
        let mut plans = Vec::with_capacity(element.attrs.len());
        for slot in &element.attrs {
            let (name, value) = match slot {
                AttrSlot::Inline { name, value, .. } => (name, value),
                AttrSlot::Write { span, .. } | AttrSlot::Event { span, .. } => {
                    return Err(Unsupported::new(*span, "runtime attribute").into());
                }
                AttrSlot::Ref(shape) => {
                    return Err(Unsupported::new(shape.span, "ref").into());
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
        special_case_properties(&element.tag, &mut plans, element.span)?;
        dedupe(&mut plans);
        if plans.iter().any(|plan| plan.key == "style") {
            if !self.options.inline_styles {
                return Err(Unsupported::new(element.span, "style without inlineStyles").into());
            }
            merge_static_styles(&mut plans);
        }
        let has_children = element.flags.has_jsx_children;
        for plan in &plans {
            // Explicit JSX children win over `textContent` on a template root.
            if root && has_children && plan.key == "textContent" {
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
                PlanValue::None | PlanValue::Literal(_) | PlanValue::Folded(_) => {
                    return Err(Unsupported::new(element.span, "runtime attribute").into());
                }
            };
            match value {
                None => append_bare_attribute(html, &plan.key, self.options.omit_attribute_spacing),
                Some(value) => append_attribute(
                    html,
                    &plan.key,
                    &value,
                    self.options.omit_quotes,
                    self.options.omit_attribute_spacing,
                ),
            }
        }
        Ok(())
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

/// The text a folded child contributes.
fn static_text(value: &PlanExpr, element: &Element) -> Result<String, Refusal> {
    match value {
        PlanExpr::Folded(value) => Ok(value.clone().into_text()),
        PlanExpr::Source(_) | PlanExpr::Synth(_) => {
            Err(Unsupported::new(element.span, "dynamic child").into())
        }
    }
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
            PlanNode::Insert(insert) => {
                html.push_str(&escape_text_value(&static_text(&insert.value, element)?));
            }
            PlanNode::Element(_)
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
/// What would become a `prop:` write or textarea content is unsupported.
fn special_case_properties(
    tag: &str,
    plans: &mut [PlannedAttribute<'_>],
    span: Span,
) -> Result<(), Refusal> {
    let upper = tag.to_ascii_uppercase();
    let properties: &[&str] = match upper.as_str() {
        "INPUT" => &["value", "defaultValue", "checked", "defaultChecked"],
        "SELECT" => &["value"],
        "OPTION" => &["value", "selected", "defaultSelected"],
        "TEXTAREA" => &["value", "defaultValue"],
        "VIDEO" | "AUDIO" => &["muted", "defaultMuted"],
        _ => return Ok(()),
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
            return Err(Unsupported::new(span, "stateful property").into());
        }
        if property != attribute {
            plans[index].key = attribute;
        }
    }
    Ok(())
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
fn needs_import_node(element: &Element) -> bool {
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

/// Registers a template, deduplicated on its markup (the first registration keeps its name,
/// flag and location).
fn register(
    templates: &mut Vec<Template>,
    names: &mut Names<'_>,
    template: TemplateHtml,
    flag: Option<u8>,
    span: Span,
) -> String {
    if let Some(existing) = templates.iter().find(|t| t.html == template.html) {
        return existing.name.clone();
    }
    let name = names.fresh("_tmpl$");
    templates.push(Template {
        name: name.clone(),
        html: template.html,
        closed: template.closed,
        flag,
        span,
    });
    name
}

/// 1-based line and 1-based UTF-16 column of a byte offset.
fn line_and_column(source: &str, offset: u32) -> (usize, usize) {
    let offset = (offset as usize).min(source.len());
    let mut line = 1;
    let mut line_start = 0;
    let mut chars = source[..offset].char_indices().peekable();
    while let Some((position, ch)) = chars.next() {
        let next = match ch {
            '\r' => {
                if chars.peek().is_some_and(|(_, next)| *next == '\n') {
                    let (next_position, next) = chars.next().expect("peeked line feed");
                    next_position + next.len_utf8()
                } else {
                    position + ch.len_utf8()
                }
            }
            '\n' | '\u{2028}' | '\u{2029}' => position + ch.len_utf8(),
            _ => continue,
        };
        line += 1;
        line_start = next;
    }
    let column = source[line_start..offset].encode_utf16().count();
    (line, column + 1)
}

// Building nodes from a layout.

fn identifier<'a>(ast: &AstBuilder<'a>, span: Span, name: &str) -> Expression<'a> {
    Expression::new_identifier(span, Ident::from_str_in(name, ast), ast)
}

fn call<'a>(
    ast: &AstBuilder<'a>,
    span: Span,
    callee: Expression<'a>,
    arguments: ArenaVec<'a, Argument<'a>>,
) -> Expression<'a> {
    Expression::new_call_expression(span, callee, None, arguments, false, ast)
}

fn var_statement<'a>(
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

/// A root's value and the setup statements that must run first: `_tmpl$()` alone, or
/// `var _el$ = _tmpl$();` plus its operations, with `_el$` as the value.
pub fn build_root<'a>(
    ast: &AstBuilder<'a>,
    root: &Root,
    layout: &RootLayout,
) -> (Expression<'a>, Vec<Statement<'a>>) {
    let span = root.span;
    let template = call(
        ast,
        span,
        identifier(ast, span, &layout.template),
        ArenaVec::new_in(ast),
    );
    if !layout.has_setup() {
        return (template, Vec::new());
    }
    let element = &layout.element;
    let mut setup = Vec::with_capacity(layout.operations.len() + 1);
    setup.push(var_statement(ast, span, element, template));
    for operation in &layout.operations {
        setup.push(match operation {
            Operation::ClaimElement => {
                let argument = Argument::from(identifier(ast, SPAN, element));
                let claim = call(
                    ast,
                    SPAN,
                    identifier(ast, SPAN, "_$claimElement"),
                    ArenaVec::from_value_in(argument, ast),
                );
                Statement::new_expression_statement(SPAN, claim, ast)
            }
            Operation::OwnerContext => {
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
        });
    }
    (identifier(ast, span, element), setup)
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
    let params = FormalParameters::boxed(
        span,
        FormalParameterKind::ArrowFormalParameters,
        ArenaVec::new_in(ast),
        None,
        ast,
    );
    let arrow = Expression::new_arrow_function_expression(
        span,
        false,
        None,
        params,
        None,
        ArrowFunctionBody::FunctionBody(return_body(ast, span, setup, value)),
        ast,
    );
    call(ast, span, arrow, ArenaVec::new_in(ast))
}

/// The helper imports, then the template declarations, for the top of the module.
pub fn build_prelude<'a>(
    ast: &AstBuilder<'a>,
    imports: &Imports,
    layout: &Layout,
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

#[cfg(test)]
mod tests {
    use super::line_and_column;

    #[test]
    fn locations_count_utf16_columns_from_one() {
        assert_eq!(line_and_column("é🚀\nab", 8), (2, 2));
        assert_eq!(line_and_column("é🚀x", 6), (1, 4));
        assert_eq!(line_and_column("a\r\nb", 3), (2, 1));
        assert_eq!(line_and_column("", 0), (1, 1));
    }
}
