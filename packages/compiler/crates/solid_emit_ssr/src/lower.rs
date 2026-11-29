//! Lays out one template root: its parts and values, in the order legacy writes them
//! (`ssr_template`), the temps its holes assign, allocating names in legacy's order, and the
//! compile errors it meets on the way.

use oxc_span::{SPAN, Span};
use solid_kernel::{Diagnostic, Imports, Names};
use solid_plan::{
    AttrSlot, Element, Hole, Insert, InsertKind, PlanExpr, PlanNode, RootSite, Unsupported,
};

use crate::template::Parts;
use crate::{
    Attribute, Init, Refusal, RootLayout, SsrEmitter, Temp, Template, Value, attrs, helper_rank,
    register,
};

/// The state of laying out one template root, and the module-wide state every root shares.
pub(crate) struct Lowering<'e, 'o, 'n, 't, 'p> {
    pub(crate) emitter: &'e SsrEmitter<'o>,
    pub(crate) names: &'n mut Names<'t>,
    pub(crate) imports: &'n mut Imports,
    templates: &'n mut Vec<Template>,
    source: &'e str,
    values: Vec<Value<'p>>,
    /// The temps in hoisting order; a group empties the slots of all but its first member.
    temps: Vec<Option<Temp<'p>>>,
    /// Stateful properties' temps, assigned after the others and never grouped.
    post: Vec<Temp<'p>>,
    /// The temps a group may take: attribute thunks.
    groupable: Vec<String>,
    /// A value written in place holds a function with a statement body.
    pub(crate) inline_function: bool,
}

/// Whether the select an element sits in (in the same template) binds a value: its options then
/// get a hole that asks whether they are selected.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Select {
    /// Outside any select.
    None,
    /// Inside a select with no `value`.
    Unbound,
}

impl<'e, 'o, 'n, 't, 'p> Lowering<'e, 'o, 'n, 't, 'p> {
    pub(crate) fn new(
        emitter: &'e SsrEmitter<'o>,
        names: &'n mut Names<'t>,
        imports: &'n mut Imports,
        templates: &'n mut Vec<Template>,
        source: &'e str,
    ) -> Self {
        Self {
            emitter,
            names,
            imports,
            templates,
            source,
            values: Vec::new(),
            temps: Vec::new(),
            post: Vec::new(),
            groupable: Vec::new(),
            inline_function: false,
        }
    }

    pub(crate) fn request(&mut self, helper: &str) {
        let module = self.emitter.options.module_name;
        self.imports
            .request(helper_rank(helper), module, helper, &format!("_${helper}"));
    }

    /// Lays out a template root: its markup and holes, the groups of its attribute thunks, then
    /// `validate` on its markup, then its template's registration.
    pub(crate) fn root(
        mut self,
        element: &'p Element,
        site: RootSite,
        order: usize,
    ) -> Result<RootLayout<'p>, Refusal> {
        let mut parts = Parts::open(&element.tag);
        self.element(element, &mut parts, Select::None)?;
        self.group();
        // Legacy places a statement's setup when the statement is done, and the first function
        // body its walk enters before (a later declarator's, or one in a value written in
        // place) takes it instead, declaring the temps where the root cannot read them.
        let statement_function = match site {
            RootSite::VarInit {
                function_follows, ..
            } => function_follows || self.inline_function,
            RootSite::Return { .. } => self.inline_function,
            RootSite::Expression
            | RootSite::ClassField { .. }
            | RootSite::ArrowClassField { .. } => false,
        };
        if statement_function && !self.temps.is_empty() {
            return Err(Unsupported::new(element.span, "SSR setup a function body takes").into());
        }
        if self.emitter.options.validate {
            self.validate(element, &parts)?;
        }
        let (template, count) = register(self.templates, self.names, parts.parts);
        self.request("ssr");
        let mut temps: Vec<Temp<'p>> = self.temps.into_iter().flatten().collect();
        temps.extend(self.post);
        Ok(RootLayout {
            span: element.span,
            order,
            template,
            parts: count,
            values: self.values,
            temps,
        })
    }

    /// A value joining the parts here.
    pub(crate) fn value(&mut self, parts: &mut Parts, value: Value<'p>) {
        self.values.push(value);
        parts.hole();
    }

    /// Babel's `hoistExpression`: a temp for `init`, read where the hole is. `groupable` lets
    /// a group take it; `post` assigns it after every other temp (a stateful property).
    pub(crate) fn hoist(
        &mut self,
        parts: &mut Parts,
        span: Span,
        init: Init<'p>,
        groupable: bool,
        post: bool,
    ) {
        let name = self.names.fresh("_v$");
        let temp = Temp {
            name: name.clone(),
            init,
        };
        if post {
            self.post.push(temp);
        } else {
            self.temps.push(Some(temp));
            if groupable {
                self.groupable.push(name.clone());
            }
        }
        self.value(parts, Value::Temp { name, span });
    }

    /// A temp the template does not read (a ref).
    pub(crate) fn declare(&mut self, name: String, init: Init<'p>) {
        self.temps.push(Some(Temp { name, init }));
    }

    /// Babel's `groupAttributeClosures`: each run of two or more adjacent groupable values
    /// becomes one `_g$ = _$ssrGroup(() => [...bodies], n)`, read n times. Runs are named from
    /// the last; the group takes its first member's slot.
    fn group(&mut self) {
        if self.groupable.len() < 2 {
            return;
        }
        let groupable = |value: &Value<'_>| match value {
            Value::Temp { name, .. } => self.groupable.iter().any(|other| other == name),
            Value::Attribute(_) => false,
        };
        let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
        let mut start = None;
        for index in 0..=self.values.len() {
            match (self.values.get(index).is_some_and(groupable), start) {
                (true, None) => start = Some(index),
                (true, Some(_)) => {}
                (false, Some(first)) => {
                    if index - first >= 2 {
                        runs.push(first..index);
                    }
                    start = None;
                }
                (false, None) => {}
            }
        }
        for run in runs.into_iter().rev() {
            let mut members = Vec::with_capacity(run.len());
            let mut first_slot = None;
            for value in &self.values[run.clone()] {
                let Value::Temp { name, .. } = value else {
                    unreachable!("a run holds temps");
                };
                let slot = self
                    .temps
                    .iter()
                    .position(|temp| temp.as_ref().is_some_and(|temp| &temp.name == name))
                    .expect("a groupable temp is hoisted");
                first_slot.get_or_insert(slot);
                match self.temps[slot].take().map(|temp| temp.init) {
                    Some(Init::Attribute(attribute)) => members.push(attribute),
                    _ => unreachable!("only attribute thunks group"),
                }
            }
            let name = self.names.fresh("_g$");
            self.request("ssrGroup");
            let count = members.len();
            self.temps[first_slot.expect("a run has members")] = Some(Temp {
                name: name.clone(),
                init: Init::Group(members),
            });
            self.values.splice(
                run,
                (0..count).map(|_| Value::Temp {
                    name: name.clone(),
                    span: SPAN,
                }),
            );
        }
    }

    /// `validate` on the template's markup, parsed under its SVG or MathML owner; a document
    /// shell with a content hole is not checked (the hole may render its head or body).
    fn validate(&self, element: &Element, parts: &Parts) -> Result<(), Refusal> {
        let (mut html, content_holes) = parts.validation_markup();
        if let Some(wrapper) = solid_html::xml_wrapper(&element.tag, element.xmlns.as_deref()) {
            html = format!("<{wrapper}>{html}</{wrapper}>");
        }
        if content_holes && html.starts_with("<html>") {
            return Ok(());
        }
        match solid_html::validate::markup_error(self.source, element.span, &html) {
            Some(error) => Err(Refusal::Error(error)),
            None => Ok(()),
        }
    }

    /// One native element of the template, after `<tag` (Babel's SSR `transformElement`).
    fn element(
        &mut self,
        element: &'p Element,
        parts: &mut Parts,
        select: Select,
    ) -> Result<(), Refusal> {
        if let Some(error) = removed_attribute(element, self.source) {
            return Err(Refusal::Error(error));
        }
        if element.spread.is_some() {
            return Err(Unsupported::new(element.span, "SSR spread element").into());
        }
        let tag = element.tag.as_str();
        // A bound `<select value>` hands its state to its options; an option outside a select
        // asks its owner.
        let select = if tag == "select" {
            if has_attribute(element, "value") {
                return Err(Unsupported::new(element.span, "SSR select value").into());
            }
            Select::Unbound
        } else {
            select
        };
        if tag == "option" && select != Select::Unbound {
            return Err(Unsupported::new(element.span, "SSR option").into());
        }
        let attributes = attrs::plan(element)?;
        for attribute in &attributes {
            attrs::append(self, tag, attribute, parts)?;
        }
        parts.push_str(">");
        if solid_html::is_void_element(tag) {
            return Ok(());
        }
        // HTML's `<script>` and `<style>` are raw text: their children are not escaped.
        let raw = matches!(tag, "script" | "style") && !element.flags.foreign_raw_text;
        self.children(element, parts, raw, select)?;
        parts.push_str("</");
        parts.push_str(tag);
        parts.push_str(">");
        Ok(())
    }

    fn children(
        &mut self,
        element: &'p Element,
        parts: &mut Parts,
        raw: bool,
        select: Select,
    ) -> Result<(), Refusal> {
        if element.children_source != solid_plan::ChildrenSource::Jsx {
            return Err(Unsupported::new(element.span, "SSR children attribute").into());
        }
        for child in &element.children {
            match child {
                PlanNode::Text(text) => parts.push_str(text),
                PlanNode::Element(child) => {
                    parts.push_str("<");
                    parts.push_str(&child.tag);
                    self.element(child, parts, select)?;
                }
                PlanNode::Insert(insert) => match &insert.folded {
                    Some(value) if !insert.spread => {
                        let text = value.clone().into_text();
                        if raw {
                            parts.push_str(&text);
                        } else {
                            parts.push_str(&solid_html::escape_text_value(&text));
                        }
                    }
                    _ => self.hole(insert, parts, raw)?,
                },
                PlanNode::Fragment(fragment) => {
                    return Err(Refusal::Error(Diagnostic::error(
                        "solid/fragment-child",
                        fragment.span,
                        format!(
                            "Fragments can only be used top level in JSX. Not used under a <{}>.",
                            element.tag
                        ),
                    )));
                }
                PlanNode::Component(component) => {
                    return Err(Unsupported::new(component.span, "SSR component child").into());
                }
                PlanNode::Foreign(_) => {
                    return Err(Unsupported::new(element.span, "SSR foreign element").into());
                }
            }
        }
        Ok(())
    }

    /// A child hole: its value behind a thunk when it reads something reactive (no callee
    /// unwrap), escaped unless the text is raw, in a temp.
    fn hole(&mut self, insert: &'p Insert, parts: &mut Parts, raw: bool) -> Result<(), Refusal> {
        let PlanExpr::Source(value) = &insert.value else {
            return Err(Unsupported::new(insert.span, "SSR lowered Show").into());
        };
        let thunk = match (&insert.hole, insert.kind) {
            (_, InsertKind::Static | InsertKind::Once) => false,
            (Hole::Raw | Hole::Thunk | Hole::Callee, InsertKind::Dynamic) => true,
            (Hole::Condition(condition), InsertKind::Dynamic) => {
                if *condition != solid_plan::Condition::Unchanged {
                    return Err(Unsupported::new(insert.span, "SSR condition").into());
                }
                // Babel's `transformCondition` imports the memo before it knows it needs one.
                let options = self.emitter.options;
                if let Some(memo) = options.memo_wrapper {
                    self.imports.request(
                        helper_rank("memo"),
                        options.module_name,
                        memo,
                        &format!("_${memo}"),
                    );
                }
                true
            }
        };
        self.hoist(
            parts,
            insert.span,
            Init::Child {
                value: *value,
                span: insert.span,
                thunk,
                escape: !raw,
            },
            false,
            false,
        );
        Ok(())
    }

    /// An attribute that reads nothing reactive, written in place.
    pub(crate) fn inline_attribute(&mut self, parts: &mut Parts, attribute: Attribute<'p>) {
        self.value(parts, Value::Attribute(attribute));
    }
}

/// The compile error for the element's first removed 1.x attribute, at its `line:column`.
fn removed_attribute(element: &Element, source: &str) -> Option<Diagnostic> {
    let removed = element.removed.as_ref()?;
    let (line, column) = solid_kernel::location::line_column(source, removed.span.start);
    Some(Diagnostic::error(
        "solid/removed-attribute",
        removed.span,
        format!("{} ({line}:{})", removed.message(&element.tag), column + 1),
    ))
}

/// Whether the element has an attribute named `name` (any value).
fn has_attribute(element: &Element, name: &str) -> bool {
    element.attrs.iter().any(|slot| match slot {
        AttrSlot::Inline { name: key, .. }
        | AttrSlot::Write { name: key, .. }
        | AttrSlot::Event { name: key, .. } => key == name,
        AttrSlot::Ref(_) => false,
    })
}
