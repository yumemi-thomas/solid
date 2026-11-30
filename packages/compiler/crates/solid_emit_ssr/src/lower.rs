//! Lays out one template: its parts and values, in the order legacy writes them
//! (`ssr_template`), the temps its holes assign, allocating names in legacy's order, and the
//! compile errors it meets on the way.

use oxc_span::{SPAN, Span};
use solid_kernel::{Diagnostic, Imports, Names};
use solid_plan::{AttrSlot, Element, Hole, Insert, InsertKind, PlanExpr, PlanNode, Unsupported};

use crate::template::Parts;
use crate::{
    Attribute, ChildForm, ChildValue, Init, NodeLayout, Prelude, Refusal, SsrEmitter, Temp,
    TemplateLayout, Value, attrs, helper_rank, register, register_as_written,
};

/// The state of laying out one template, and the state every template of the module shares.
pub(crate) struct Lowering<'e, 'o, 'n, 't, 'p> {
    pub(crate) emitter: &'e SsrEmitter<'o>,
    pub(crate) names: &'n mut Names<'t>,
    pub(crate) imports: &'n mut Imports,
    /// The templates, link objects and skip predicates registered so far.
    prelude: &'n mut Prelude,
    /// The temps of the root's templates lowered in place, in the order legacy pushes them.
    bare: &'n mut Vec<String>,
    pub(crate) source: &'e str,
    /// Which nodes hold which roots, and the source subtrees the outputs drop.
    extents: &'e solid_semantic::Extents,
    dropped: &'n mut solid_plan::Dropped,
    values: Vec<Value<'p>>,
    /// The temps in hoisting order; a group empties the slots of all but its first member.
    temps: Vec<Option<Temp<'p>>>,
    /// Stateful properties' temps, assigned after the others and never grouped.
    post: Vec<Temp<'p>>,
    /// The temps a group may take: attribute thunks.
    groupable: Vec<String>,
}

/// The select an element sits in, in the same template: a bound one's state (`_s$`, from
/// `_$ssrSelect(value)`) is what its holes render under and its options ask.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Select {
    /// Outside any select.
    None,
    /// Inside a select with no `value`: its options get no hole.
    Unbound,
    Bound(String),
}

impl Select {
    pub(crate) fn state(&self) -> Option<&str> {
        match self {
            Select::Bound(name) => Some(name),
            Select::None | Select::Unbound => None,
        }
    }
}

impl<'e, 'o, 'n, 't, 'p> Lowering<'e, 'o, 'n, 't, 'p> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        emitter: &'e SsrEmitter<'o>,
        names: &'n mut Names<'t>,
        imports: &'n mut Imports,
        prelude: &'n mut Prelude,
        bare: &'n mut Vec<String>,
        source: &'e str,
        extents: &'e solid_semantic::Extents,
        dropped: &'n mut solid_plan::Dropped,
    ) -> Self {
        Self {
            emitter,
            names,
            imports,
            prelude,
            bare,
            source,
            extents,
            dropped,
            values: Vec::new(),
            temps: Vec::new(),
            post: Vec::new(),
            groupable: Vec::new(),
        }
    }

    pub(crate) fn request(&mut self, helper: &str) {
        let module = self.emitter.options.module_name;
        self.imports
            .request(helper_rank(helper), module, helper, &format!("_${helper}"));
    }

    /// A lowering for another template, sharing this one's module state.
    pub(crate) fn fresh(&mut self) -> Lowering<'e, 'o, '_, 't, 'p> {
        Lowering::new(
            self.emitter,
            self.names,
            self.imports,
            self.prelude,
            self.bare,
            self.source,
            self.extents,
            self.dropped,
        )
    }

    /// Leaves the source subtree of `node` out of the output: the roots in it are never laid
    /// out.
    pub(crate) fn drop_source(&mut self, node: oxc_syntax::node::NodeId) {
        self.dropped.push(self.extents, node);
    }

    /// Keeps the source subtree of `node` in the output, inside a dropped one.
    pub(crate) fn keep_source(&mut self, node: oxc_syntax::node::NodeId) {
        self.dropped.keep(self.extents, node);
    }

    /// A temp declared bare in the scope around the root as it is allocated (a link
    /// attribute's `_lv$`, which Babel pushes while the attribute is transformed).
    pub(crate) fn bare_temp(&mut self, name: &str) {
        self.bare.push(name.to_owned());
    }

    /// The name of a static anchor's link-attribute object, registered once per set of entries.
    pub(crate) fn link_object(&mut self, entries: Vec<(String, String)>) -> String {
        let objects = &mut self.prelude.link_objects;
        if let Some((name, _)) = objects.iter().find(|(_, e)| *e == entries) {
            return name.clone();
        }
        let name = self.names.fresh("_lk$");
        objects.push((name.clone(), entries));
        name
    }

    /// The name of a spread element's skip predicate, registered once per set of keys.
    pub(crate) fn skip(&mut self, keys: Vec<String>) -> String {
        let skips = &mut self.prelude.skips;
        if let Some((name, _)) = skips.iter().find(|(_, k)| *k == keys) {
            return name.clone();
        }
        let name = self.names.fresh("_sk$");
        skips.push((name.clone(), keys));
        name
    }

    /// Registers a template's parts (see [`register`]), or as written.
    pub(crate) fn register(&mut self, parts: Vec<String>, as_written: bool) -> (String, usize) {
        if as_written {
            register_as_written(&mut self.prelude.templates, self.names, parts)
        } else {
            register(&mut self.prelude.templates, self.names, parts)
        }
    }

    /// Imports the memo helper (when `memoWrapper` is on).
    pub(crate) fn request_memo(&mut self) {
        let options = self.emitter.options;
        if let Some(memo) = options.memo_wrapper {
            self.imports.request(
                helper_rank("memo"),
                options.module_name,
                memo,
                &format!("_${memo}"),
            );
        }
    }

    /// A native element lowered in place (a component's, a fragment's or a spread element's
    /// child): a template whose temps are assigned before its value and declared bare in the
    /// scope around the root, or a spread element. `top_level` lays it out as a template of
    /// its own (Babel's `topLevel`: a hydration key, attribute groups), which a spread
    /// element's child is not; `as_written` registers its markup unconverted (a raw-text
    /// spread element's child).
    pub(crate) fn in_place(
        &mut self,
        element: &'p Element,
        top_level: bool,
        as_written: bool,
    ) -> Result<NodeLayout<'p>, Refusal> {
        if element.spread.is_some() {
            return self
                .spread_element(element, top_level)
                .map(NodeLayout::Spread);
        }
        let layout = self.fresh().template_with(element, top_level, as_written)?;
        self.bare
            .extend(layout.temps.iter().map(|temp| temp.name.clone()));
        Ok(NodeLayout::Template(layout))
    }

    /// Lays out a template root. Where the splicer hoists its setup, its temps are one `var`
    /// before its statement (legacy let a function body its walk entered first take them).
    pub(crate) fn template(self, element: &'p Element) -> Result<TemplateLayout<'p>, Refusal> {
        self.template_with(element, true, false)
    }

    /// Lays out a template: its markup and holes, the groups of its attribute thunks (in a
    /// template of its own), then `validate` on its markup, then its template's registration.
    fn template_with(
        mut self,
        element: &'p Element,
        top_level: bool,
        as_written: bool,
    ) -> Result<TemplateLayout<'p>, Refusal> {
        let mut parts = Parts::open(&element.tag);
        // A hydratable template's key is its first temp, read right after its tag.
        if top_level && self.emitter.options.hydratable {
            self.request("ssrHydrationKey");
            self.hoist(&mut parts, element.span, Init::HydrationKey, false, false);
        }
        self.element(element, &mut parts, Select::None)?;
        if top_level {
            self.group();
        }
        if self.emitter.options.validate {
            self.validate(element, &parts)?;
        }
        let (template, count) = if as_written {
            register_as_written(&mut self.prelude.templates, self.names, parts.parts)
        } else {
            register(&mut self.prelude.templates, self.names, parts.parts)
        };
        let mut temps: Vec<Temp<'p>> = self.temps.into_iter().flatten().collect();
        temps.extend(self.post);
        Ok(TemplateLayout {
            span: element.span,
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
                members.push(
                    self.temps[slot]
                        .take()
                        .expect("a groupable temp is hoisted once")
                        .init,
                );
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
        let tag = element.tag.as_str();
        // A bound `<select value>` reads its value once into a state its holes render under and
        // its options ask; its `value` attribute is not written.
        let mut bound_value: &[usize] = &[];
        let select = match element.selection.as_deref() {
            Some(solid_plan::Selection::Select { slots, value }) if tag == "select" => {
                bound_value = slots;
                match value {
                    solid_plan::SelectionValue::Empty => Select::Unbound,
                    value @ (solid_plan::SelectionValue::Bare
                    | solid_plan::SelectionValue::Text { .. }
                    | solid_plan::SelectionValue::Expression { .. }) => {
                        let name = self.names.fresh("_s$");
                        self.request("ssrSelect");
                        self.declare(
                            name.clone(),
                            Init::Select {
                                span: element.span,
                                value,
                            },
                        );
                        Select::Bound(name)
                    }
                }
            }
            _ if tag == "select" => Select::Unbound,
            _ => select,
        };
        // An option asks whether it is selected, of its select's state or (outside one) of its
        // owner's.
        let option = match element.selection.as_deref() {
            Some(solid_plan::Selection::Option {
                jsx: Some(span), ..
            }) if tag == "option" && select != Select::Unbound => {
                return Err(Refusal::Error(option_value_jsx(*span, self.source)));
            }
            Some(solid_plan::Selection::Option {
                value, selected, ..
            }) if tag == "option" && select != Select::Unbound => {
                attrs::option(self, element.span, value, selected.as_ref(), select.state())
            }
            _ => None,
        };
        // An attribute's value is dropped with the roots in it unless the element writes it: a
        // ref, a written attribute, the content, a bound select's or an option's value.
        for slot in &element.attrs {
            attrs::slot_source(slot, &mut |node| self.drop_source(node));
        }
        match element.selection.as_deref() {
            Some(solid_plan::Selection::Select {
                value: solid_plan::SelectionValue::Expression { value, .. },
                ..
            }) if tag == "select" => self.keep_source(value.0),
            Some(solid_plan::Selection::Option {
                value, selected, ..
            }) if option.is_some() => {
                if let solid_plan::OptionValue::Attribute(
                    solid_plan::SelectionValue::Expression { value, .. },
                )
                | solid_plan::OptionValue::Child(value) = value
                {
                    self.keep_source(value.0);
                }
                if let Some(solid_plan::SelectionValue::Expression { value, .. }) = selected {
                    self.keep_source(value.0);
                }
            }
            _ => {}
        }
        let (attributes, link_claim, textarea) = attrs::plan(element, bound_value)?;
        // A link-claim anchor's link attributes, as its link hole reads them.
        let mut links = link_claim.then(Vec::new);
        let mut content = attrs::Content::default();
        for attribute in &attributes {
            attrs::append(self, tag, attribute, parts, links.as_mut(), &mut content)?;
        }
        if let Some(entries) = links {
            attrs::link_claim(self, element.span, entries, parts);
        }
        if let Some((attribute, dynamic)) = option {
            if dynamic {
                self.hoist(parts, element.span, Init::Attribute(attribute), true, false);
            } else {
                self.inline_attribute(parts, attribute);
            }
        }
        parts.push_str(">");
        if solid_html::is_void_element(tag) {
            return Ok(());
        }
        // HTML's `<script>` and `<style>` are raw text, and `innerHTML` is markup: their children
        // are not escaped.
        let raw =
            (matches!(tag, "script" | "style") && !element.flags.foreign_raw_text) || content.raw;
        // Hydratable output boxes each hole of an element with several children in markers.
        let markers = self.emitter.options.hydratable && element.flags.several_children;
        if let Some(value) = textarea {
            // A textarea's default value replaces its children, dropped with the roots in them.
            for child in &element.children {
                self.dropped.push_node(self.extents, child);
            }
            self.textarea_value(&value, parts, raw, select.state())?;
        } else {
            if element.children_source == solid_plan::ChildrenSource::Jsx {
                self.children(element, parts, raw, markers, &select)?;
            }
            // Without JSX children (a `children` attribute the DOM renders counts as none), the
            // last child property is the content.
            let jsx_children = element.flags.has_jsx_children
                && element.children_source == solid_plan::ChildrenSource::Jsx;
            if !jsx_children && let Some(property) = content.last {
                self.child_property(property, parts, raw, select.state())?;
            }
        }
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
        markers: bool,
        select: &Select,
    ) -> Result<(), Refusal> {
        let open = |parts: &mut Parts| {
            if markers {
                parts.push_str("<!--$-->");
            }
        };
        let close = |parts: &mut Parts| {
            if markers {
                parts.push_str("<!--/-->");
            }
        };
        for child in &element.children {
            match child {
                PlanNode::Text { value: text, .. } => parts.push_str(text),
                // A spread element is a hole of its own, lowered before the hole takes its name.
                PlanNode::Element(child) if child.spread.is_some() => {
                    let layout = self.spread_element(child, false)?;
                    self.select_in(select.state());
                    let init = Init::Spread {
                        layout: Box::new(layout),
                        select: select.state().map(str::to_owned),
                    };
                    self.hoist(parts, child.span, init, false, false);
                }
                PlanNode::Element(child) => {
                    parts.push_str("<");
                    parts.push_str(&child.tag);
                    self.element(child, parts, select.clone())?;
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
                    _ => {
                        open(parts);
                        self.hole(insert, parts, raw, select.state())?;
                        close(parts);
                    }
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
                    // Lowered whole before the hole takes its name.
                    let layout = self.component(component)?;
                    self.select_in(select.state());
                    open(parts);
                    self.hoist(
                        parts,
                        component.span,
                        Init::Component {
                            layout: Box::new(layout),
                            escape: !raw,
                            select: select.state().map(str::to_owned),
                        },
                        false,
                        false,
                    );
                    close(parts);
                }
                PlanNode::Foreign(_) => {
                    return Err(
                        Unsupported::internal(element.span, "foreign child of an element").into(),
                    );
                }
            }
        }
        Ok(())
    }

    /// A child hole, in a temp.
    fn hole(
        &mut self,
        insert: &'p Insert,
        parts: &mut Parts,
        raw: bool,
        select: Option<&str>,
    ) -> Result<(), Refusal> {
        let init = self.child(insert, raw, select)?;
        self.hoist(parts, insert.span, init, false, false);
        Ok(())
    }

    /// A textarea's default value as its one child (Babel's `transformSpecialCaseAttributes`
    /// replacement): a string as JSX text (escaped, then trimmed as JSX text is), a value known
    /// at compile time as static text, any other a hole that never reserves hydration ids.
    fn textarea_value(
        &mut self,
        value: &attrs::Planned<'p>,
        parts: &mut Parts,
        raw: bool,
        select: Option<&str>,
    ) -> Result<(), Refusal> {
        use solid_plan::Confident;
        let text = match &value.value {
            attrs::Value::Text(text) => {
                let text = solid_plan::text::trim_jsx_text(&solid_html::escape_text_value(text));
                parts.push_str(&text);
                return Ok(());
            }
            attrs::Value::Folded(Confident::Str(text)) => text.clone(),
            attrs::Value::Folded(Confident::Num(number)) => {
                solid_semantic::static_value::format_number(*number)
            }
            attrs::Value::Runtime(AttrSlot::Write {
                child: Some(insert),
                object,
                ..
            }) => match &insert.folded {
                Some(folded) => folded.clone().into_text(),
                None => {
                    let PlanExpr::Source(source) = &insert.value else {
                        unreachable!("an attribute value comes from source");
                    };
                    let init = self
                        .child_with(insert, ChildValue::Source(*source), raw, false, select)?
                        .folding(object.as_deref());
                    self.hoist(parts, insert.span, init, false, false);
                    return Ok(());
                }
            },
            // A boolean child renders nothing.
            attrs::Value::Bare | attrs::Value::Folded(Confident::Bool(_)) => return Ok(()),
            attrs::Value::Runtime(_) => {
                return Err(Unsupported::internal(value.span, "textarea value not folded").into());
            }
        };
        if raw {
            parts.push_str(&text);
        } else {
            parts.push_str(&solid_html::escape_text_value(&text));
        }
        Ok(())
    }

    /// The last child property as the content (Babel's pseudo child): a value known at compile
    /// time written into the markup (`innerHTML`'s opaque to `validate`), any other value a hole,
    /// a `textContent` one groupable. Hydratable output writes a `textContent` as
    /// `value || " "`, which a text node needs a character of.
    fn child_property(
        &mut self,
        property: attrs::ChildProperty<'p>,
        parts: &mut Parts,
        raw: bool,
        select: Option<&str>,
    ) -> Result<(), Refusal> {
        use attrs::{ChildKey, ChildPropertyValue};
        use solid_plan::Confident;
        let text_node = self.emitter.options.hydratable && property.key == ChildKey::TextContent;
        let text = match property.value {
            ChildPropertyValue::Text(text) => text,
            ChildPropertyValue::Folded(Confident::Str(text)) => text.as_str(),
            ChildPropertyValue::Folded(Confident::Num(number)) => {
                let text = if text_node && (*number == 0.0 || number.is_nan()) {
                    " ".to_owned()
                } else {
                    solid_semantic::static_value::format_number(*number)
                };
                parts.push_str(&text);
                return Ok(());
            }
            // A boolean renders nothing, as a boolean child does.
            ChildPropertyValue::Folded(Confident::Bool(_)) => return Ok(()),
            // Babel evaluates `value || " "` itself: a nullish value is the space.
            ChildPropertyValue::Hole(_, true, _) if text_node => {
                parts.push_str(" ");
                return Ok(());
            }
            ChildPropertyValue::Hole(insert, _, object) => {
                let value = match (&insert.value, text_node) {
                    (PlanExpr::Source(value), true) => ChildValue::TextNode(*value),
                    (PlanExpr::Source(value), false) => ChildValue::Source(*value),
                    (PlanExpr::Folded(_) | PlanExpr::Synth(_) | PlanExpr::Show(_), _) => {
                        unreachable!("a child property's value comes from source")
                    }
                };
                // `value || " "` is a logical expression: with `wrapConditionals`, Babel's
                // `transformCondition` imports the memo, then leaves it as it is.
                if text_node
                    && insert.kind == InsertKind::Dynamic
                    && self.emitter.options.wrap_conditionals
                {
                    self.request_memo();
                }
                // Only a `children` attribute renders nodes the client allocates ids for.
                let scope = property.key == ChildKey::Children;
                let init = self
                    .child_with(insert, value, raw, scope, select)?
                    .folding(object);
                let group = property.key == ChildKey::TextContent;
                self.hoist(parts, insert.span, init, group, false);
                return Ok(());
            }
        };
        let text = if text_node && text.is_empty() {
            " "
        } else {
            text
        };
        if property.key == ChildKey::InnerHtml {
            parts.push_opaque(text);
        } else if raw {
            parts.push_str(text);
        } else {
            parts.push_str(&solid_html::escape_text_value(text));
        }
        Ok(())
    }

    /// A child hole's value: behind a thunk when it reads something reactive (no callee
    /// unwrap), its tests memoized for a condition, escaped unless the text is raw, in
    /// `_$scope(...)` when hydratable output reserves its ids.
    pub(crate) fn child(
        &mut self,
        insert: &'p Insert,
        raw: bool,
        select: Option<&str>,
    ) -> Result<Init<'p>, Refusal> {
        let value = match &insert.value {
            PlanExpr::Source(value) => ChildValue::Source(*value),
            PlanExpr::Show(ternary) => ChildValue::Show(ternary),
            PlanExpr::Folded(_) | PlanExpr::Synth(_) => unreachable!("holes come from source"),
        };
        self.child_with(insert, value, raw, true, select)
    }

    /// `child` for `value`; `may_scope` when the hole can reserve hydration ids at all.
    fn child_with(
        &mut self,
        insert: &'p Insert,
        value: ChildValue<'p>,
        raw: bool,
        may_scope: bool,
        select: Option<&str>,
    ) -> Result<Init<'p>, Refusal> {
        // A child property's value written as the content.
        if let ChildValue::Source(value) | ChildValue::TextNode(value) = &value {
            self.keep_source(value.0);
        }
        let dynamic = insert.kind == InsertKind::Dynamic;
        // Babel's `canChildSlotAllocateIds`: a hole that renders nodes later reserves its ids.
        let scope = may_scope
            && self.emitter.options.hydratable
            && insert.renders_nodes
            && (dynamic || insert.function);
        if scope {
            self.request("scope");
        }
        let form = match (&insert.hole, insert.kind) {
            (_, InsertKind::Static | InsertKind::Once) => ChildForm::Raw,
            (Hole::Raw | Hole::Thunk | Hole::Callee, InsertKind::Dynamic) => ChildForm::Thunk,
            // A text node's `value || " "` is the logical expression Babel's
            // `transformCondition` sees, and leaves as it is: the condition inside is not
            // lowered on its own (the caller imports the memo, as Babel does).
            (Hole::Condition(_), InsertKind::Dynamic)
                if matches!(value, ChildValue::TextNode(_)) =>
            {
                ChildForm::Thunk
            }
            (Hole::Condition(condition), InsertKind::Dynamic) => {
                // Babel's `transformCondition` imports the memo before it knows it needs one;
                // the memo of an outermost test is named before the hole.
                self.request_memo();
                let memo = condition.memoizes().then(|| self.names.fresh("_c$"));
                ChildForm::Condition { condition, memo }
            }
        };
        self.select_in(select);
        Ok(Init::Child {
            value,
            span: insert.span,
            form,
            escape: !raw,
            select: select.map(str::to_owned),
            scope,
            fold: None,
        })
    }

    /// Imports `ssrIn` for a hole rendered under a bound select's state.
    fn select_in(&mut self, select: Option<&str>) {
        if select.is_some() {
            self.request("ssrIn");
        }
    }

    /// An attribute that reads nothing reactive, written in place.
    pub(crate) fn inline_attribute(&mut self, parts: &mut Parts, attribute: Attribute<'p>) {
        self.value(parts, Value::Attribute(attribute));
    }
}

/// The compile error for the element's first removed 1.x attribute, at its `line:column`.
/// The compile error for JSX in an option's value, `selected` or text that the option's hole
/// reads again ([`solid_plan::OPTION_VALUE_JSX`]).
fn option_value_jsx(span: Span, source: &str) -> Diagnostic {
    let (line, column) = solid_kernel::location::line_column(source, span.start);
    Diagnostic::error(
        solid_plan::OPTION_VALUE_JSX,
        span,
        format!(
            "An <option>'s value, selected and text cannot be JSX: the server reads them again \
             to mark the selected option, which would render the JSX twice ({line}:{})",
            column + 1
        ),
    )
}

pub(crate) fn removed_attribute(element: &Element, source: &str) -> Option<Diagnostic> {
    let removed = element.removed.as_ref()?;
    let (line, column) = solid_kernel::location::line_column(source, removed.span.start);
    Some(Diagnostic::error(
        "solid/removed-attribute",
        removed.span,
        format!("{} ({line}:{})", removed.message(&element.tag), column + 1),
    ))
}
