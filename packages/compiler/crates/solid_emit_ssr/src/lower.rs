//! Lays out one template root: its parts, in the order legacy writes them (`ssr_template`), and
//! the compile errors it meets on the way.

use solid_kernel::{Diagnostic, Imports, Names};
use solid_plan::{AttrSlot, Element, PlanNode, Unsupported};

use crate::template::Parts;
use crate::{Refusal, RootLayout, SsrEmitter, Template, attrs, helper_rank, register};

/// The state of laying out one template root, and the module-wide state every root shares.
pub(crate) struct Lowering<'e, 'o, 'n, 't> {
    pub(crate) emitter: &'e SsrEmitter<'o>,
    pub(crate) names: &'n mut Names<'t>,
    pub(crate) imports: &'n mut Imports,
    pub(crate) templates: &'n mut Vec<Template>,
    pub(crate) source: &'e str,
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

impl Lowering<'_, '_, '_, '_> {
    pub(crate) fn request(&mut self, helper: &str) {
        let module = self.emitter.options.module_name;
        self.imports
            .request(helper_rank(helper), module, helper, &format!("_${helper}"));
    }

    /// Lays out a template root and registers its template; `validate` checks its markup first.
    pub(crate) fn root(&mut self, element: &Element) -> Result<RootLayout, Refusal> {
        let mut parts = Parts::open(&element.tag);
        self.element(element, &mut parts, Select::None)?;
        if self.emitter.options.validate {
            self.validate(element, &parts)?;
        }
        let (template, parts) = register(self.templates, self.names, parts.parts);
        self.request("ssr");
        Ok(RootLayout {
            span: element.span,
            template,
            parts,
        })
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
        element: &Element,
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
            attrs::append(self, attribute, parts)?;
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
        element: &Element,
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
                    _ => return Err(Unsupported::new(insert.span, "SSR hole").into()),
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
