//! Attributes: the DOM attribute planning, what the template carries, and what is written at
//! runtime (once, in the root's effect, as an event handler or as a ref).

use oxc_span::{SPAN, Span};
use solid_plan::{
    AttrSlot, Confident, ConfidentValue, Element, ExprRef, InlineValue, ObjectKey, ObjectProperty,
    ObjectValue, RefKind, Unsupported,
};

use crate::html::*;
use crate::lower::Lowering;
use crate::{
    AttrValue, Declaration, DeclarationInit, DomEmitter, EffectCall, EffectSlot, EventCall,
    EventForm, Label, Operation, RefCall, Refusal, SpreadCall, Walk, WriteCall, WriteShape,
};
pub(crate) use solid_html::{State, dom_with_state};

/// An attribute value as the DOM attribute planning moves it around.
enum PlanValue<'p> {
    None,
    Literal(String),
    /// A folded value, the expression it came from, and whether that was a literal.
    Folded(&'p Confident, ExprRef, bool),
    Slot(&'p AttrSlot),
    /// An object literal (from the write `slot`), with the properties `keep` (all when `None`);
    /// `container` is the attribute's expression (an object, or a class array ending in it).
    Object {
        slot: &'p AttrSlot,
        object: &'p ObjectValue,
        container: ExprRef,
        keep: Option<Vec<u32>>,
    },
    /// A property's value split out of an object.
    Part {
        property: &'p ObjectProperty,
        container: ExprRef,
    },
    /// `(() => { return value; })()`: a style under `inlineStyles: false`.
    NoInline(Box<PlanValue<'p>>),
}

impl PlanValue<'_> {
    /// The source subtrees the value writes when it is written: none for a literal or a folded
    /// value, which replaces its expression.
    fn sources(&self, found: &mut impl FnMut(oxc_syntax::node::NodeId)) {
        match self {
            PlanValue::None | PlanValue::Literal(_) | PlanValue::Folded(..) => {}
            PlanValue::Slot(slot) => slot_source(slot, found),
            PlanValue::Object {
                object,
                container,
                keep,
                ..
            } => match keep {
                None => found(container.0),
                Some(keep) => {
                    for &index in keep {
                        found(object.properties[index as usize].value.0);
                    }
                }
            },
            PlanValue::Part { property, .. } => found(property.value.0),
            PlanValue::NoInline(inner) => inner.sources(found),
        }
    }
}

/// The source subtree an attribute slot's value is, if it has one.
pub(crate) fn slot_source(slot: &AttrSlot, found: &mut impl FnMut(oxc_syntax::node::NodeId)) {
    let value = match slot {
        AttrSlot::Inline { expression, .. } => {
            if let Some((value, _)) = expression {
                found(value.0);
            }
            return;
        }
        AttrSlot::Write { value, .. } => value,
        AttrSlot::Event { handler, .. } => &handler.value,
        AttrSlot::Ref(reference) => &reference.value,
        // Content, which the DOM renders from the element's children.
        AttrSlot::Children(_) => return,
    };
    if let solid_plan::PlanExpr::Source(value) = value {
        found(value.0);
    }
}

/// What a planned attribute was synthesized as (Babel's `_styleProperty` / `_classProperty`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Synthesized {
    No,
    StyleProperty,
    ClassProperty,
}

struct PlannedAttribute<'p> {
    key: String,
    value: PlanValue<'p>,
    span: Span,
    /// Where the attribute it came from starts, for `sourceNames.locations`.
    offset: u32,
    synthesized: Synthesized,
    /// A static-marker comment precedes the value.
    marked: bool,
}

/// What one planned attribute contributes.
enum Disposition {
    Skip,
    /// On the template: bare (`None`) or `key=value`.
    Inline(Option<String>),
    Runtime,
}

impl DomEmitter<'_> {
    /// The DOM attribute planning: `$key` and (on namespace roots) `xmlns` dropped, the
    /// special case for stateful properties, dedupe, then Babel's style and class passes:
    /// wrapping styles when `inlineStyles` is off, merging static styles, splitting style
    /// objects, class arrays and class objects, and combining the classes left. Also returns
    /// a textarea's literal default value, moved into its content: the markup that replaces
    /// its children.
    fn plan_attributes<'p>(
        &self,
        element: &'p Element,
        skip_xmlns: bool,
    ) -> Result<(Vec<PlannedAttribute<'p>>, Option<String>), Refusal> {
        let mut plans = Vec::with_capacity(element.attrs.len());
        for slot in &element.attrs {
            let (name, span, value, marked) = match slot {
                AttrSlot::Inline {
                    name,
                    value,
                    span,
                    expression,
                    ..
                } => (
                    name,
                    *span,
                    match (value, expression) {
                        (InlineValue::Bare, _) => PlanValue::None,
                        (InlineValue::Text(text), _) => PlanValue::Literal(text.clone()),
                        (InlineValue::Folded(folded), Some((source, literal))) => {
                            PlanValue::Folded(folded, *source, *literal)
                        }
                        (InlineValue::Folded(_), None) => {
                            unreachable!("a folded value comes from an expression")
                        }
                    },
                    false,
                ),
                AttrSlot::Write {
                    name,
                    span,
                    value,
                    object,
                    marked,
                    ..
                } => {
                    let value = match (object, value) {
                        (Some(object), solid_plan::PlanExpr::Source(container)) => {
                            PlanValue::Object {
                                slot,
                                object,
                                container: *container,
                                keep: None,
                            }
                        }
                        _ => PlanValue::Slot(slot),
                    };
                    (name, *span, value, *marked)
                }
                AttrSlot::Event { name, span, .. } => (name, *span, PlanValue::Slot(slot), false),
                // Content, which the DOM renders from the element's children.
                AttrSlot::Children(_) => continue,
                AttrSlot::Ref(shape) => {
                    plans.push(PlannedAttribute {
                        key: "ref".to_owned(),
                        value: PlanValue::Slot(slot),
                        span: shape.span,
                        offset: shape.span.start,
                        synthesized: Synthesized::No,
                        marked: false,
                    });
                    continue;
                }
            };
            // `$key` is server markup identity; client-owned DOM drops it.
            if name == "$key" || (skip_xmlns && name == "xmlns") {
                continue;
            }
            plans.push(PlannedAttribute {
                key: name.clone(),
                value,
                span,
                offset: span.start,
                synthesized: Synthesized::No,
                marked,
            });
        }
        let content = match solid_html::special_case_properties(&element.tag, &mut plans, false) {
            Some(index) => Some(textarea_content(element, &plans.remove(index))?),
            None => None,
        };
        solid_html::dedupe(&mut plans);
        let styled = plans.iter().any(|plan| plan.key == "style");
        if styled && !self.options.inline_styles {
            wrap_styles_for_no_inline(&mut plans);
        }
        if styled {
            merge_static_styles(&mut plans);
            split_style_object(&mut plans);
        }
        if plans.iter().any(|plan| plan.key == "class") {
            split_class_array(&mut plans);
            split_class_list(&mut plans);
            combine_class_attributes(&mut plans, element.span)?;
        }
        Ok((plans, content))
    }

    fn disposition(&self, plan: &PlannedAttribute<'_>, tag: &str) -> Disposition {
        // A hydrating client never renders a server-only element's markup.
        if self.options.hydratable && plan.key == "$ServerOnly" {
            return Disposition::Skip;
        }
        let reserved = plan.synthesized != Synthesized::No || plan.key.starts_with("prop:");
        let runtime =
            reserved || is_child_property(&plan.key) || (tag == "select" && plan.key == "value");
        match &plan.value {
            PlanValue::None if reserved => Disposition::Runtime,
            PlanValue::None => Disposition::Inline(None),
            PlanValue::Literal(text) if !runtime => Disposition::Inline(Some(text.clone())),
            PlanValue::Folded(Confident::Bool(true), ..) if !reserved => Disposition::Inline(None),
            PlanValue::Folded(Confident::Bool(false), ..) if !reserved => Disposition::Skip,
            PlanValue::Folded(Confident::Str(text), ..) if !runtime => {
                Disposition::Inline(Some(text.clone()))
            }
            PlanValue::Folded(Confident::Num(value), ..) if !runtime => {
                Disposition::Inline(Some(solid_semantic::static_value::format_number(*value)))
            }
            PlanValue::Literal(_)
            | PlanValue::Folded(..)
            | PlanValue::Slot(_)
            | PlanValue::Object { .. }
            | PlanValue::Part { .. }
            | PlanValue::NoInline(_) => Disposition::Runtime,
        }
    }

    fn append_inline(&self, html: &mut String, key: &str, value: Option<String>) {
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

    /// The attributes of an element inlined into its parent's template, and a textarea's
    /// content from its default value; `None` when one is written at runtime (the element then
    /// needs its own reference).
    pub(crate) fn static_attributes(
        &self,
        element: &Element,
        html: &mut String,
    ) -> Result<Option<Option<String>>, Refusal> {
        let (plans, content) = self.plan_attributes(element, false)?;
        let mut pending = Vec::with_capacity(plans.len());
        for plan in &plans {
            match self.disposition(plan, &element.tag) {
                Disposition::Skip => {}
                Disposition::Inline(value) => pending.push((&plan.key, value)),
                Disposition::Runtime => return Ok(None),
            }
        }
        for (key, value) in pending {
            self.append_inline(html, key, value);
        }
        Ok(Some(content))
    }

    /// Babel's `setAttr`: how one write compiles.
    #[allow(clippy::too_many_arguments)]
    fn write_shape(
        &self,
        key: &str,
        tag: &str,
        dynamic: bool,
        literal: bool,
        checkable: bool,
        synthesized: Synthesized,
        assigns_identifier: bool,
    ) -> WriteShape {
        let (name, prop) = match key.split_once(':') {
            Some(("prop", rest)) if !rest.is_empty() => (rest, true),
            Some(("style", rest))
                if !rest.is_empty() && synthesized == Synthesized::StyleProperty =>
            {
                (rest, false)
            }
            Some(("class", rest))
                if !rest.is_empty() && synthesized == Synthesized::ClassProperty =>
            {
                (rest, false)
            }
            _ => (key, false),
        };
        match synthesized {
            Synthesized::StyleProperty => {
                return WriteShape::StyleProperty {
                    name: name.to_owned(),
                    unwrap: assigns_identifier,
                };
            }
            Synthesized::ClassProperty => {
                return WriteShape::ClassToggle {
                    name: name.to_owned(),
                    coerce: !dynamic,
                };
            }
            Synthesized::No => {}
        }
        if name == "style" {
            return WriteShape::Style;
        }
        if name == "class" {
            return WriteShape::ClassName;
        }
        let hydratable = self.options.hydratable;
        if dynamic && name == "textContent" {
            return if hydratable {
                WriteShape::SetProperty("data".to_owned())
            } else {
                WriteShape::Data
            };
        }
        let state = dom_with_state(tag, name);
        if is_child_property(name) || prop || state.is_some() {
            // `<select value>` waits for its options, and a checkable input's nullish value
            // removes the attribute: both go through the runtime. So does every locked or child
            // property when hydrating, so that hydration can adopt what the user typed before.
            if (hydratable && (state.is_some() || !prop))
                || (name == "value" && tag == "select")
                || (checkable && (name == "value" || name == "defaultValue") && !literal)
            {
                return WriteShape::SetProperty(name.to_owned());
            }
            let coalesce = (name == "value" || name == "defaultValue")
                && (tag == "input" || tag == "textarea")
                && !literal;
            if self.options.dev && state == Some(State::Stateful) {
                return WriteShape::Stateful {
                    name: name.to_owned(),
                    coalesce,
                };
            }
            return WriteShape::Member {
                name: name.to_owned(),
                coalesce,
            };
        }
        if let Some(namespace) = name
            .split_once(':')
            .and_then(|(prefix, _)| namespace(prefix))
        {
            return WriteShape::SetAttributeNs {
                namespace,
                name: name.to_owned(),
            };
        }
        WriteShape::SetAttribute(name.to_owned())
    }
}

impl<'p> Lowering<'_, '_, '_, '_, '_, 'p> {
    /// The attributes of an element with its own reference: the template's, then its runtime
    /// writes in legacy's order (event handlers, last first; writes; refs; the element claim).
    /// Returns whether a dynamic `textContent` needs a placeholder text node, and a textarea's
    /// content from its default value.
    pub(crate) fn element_attributes(
        &mut self,
        element: &'p Element,
        element_id: &str,
        skip_xmlns: bool,
        html: &mut String,
    ) -> Result<(bool, Option<String>), Refusal> {
        let emitter = self.emitter;
        if let Some(spread) = &element.spread {
            self.spread(element, spread, element_id);
            return Ok((false, None));
        }
        let (plans, content) = emitter.plan_attributes(element, skip_xmlns)?;
        // An attribute's value the planning or the template drops is dropped with the roots in
        // it; those written keep theirs.
        for slot in &element.attrs {
            slot_source(slot, &mut |node| self.drop_source(node));
        }
        let slots_before = self.effect_slots.len();
        let mut writes = Vec::new();
        let mut events = Vec::new();
        let mut refs = Vec::new();
        let mut placeholder = false;
        for plan in &plans {
            // Explicit JSX children win over `textContent`.
            if element.flags.has_jsx_children && plan.key == "textContent" {
                continue;
            }
            match emitter.disposition(plan, &element.tag) {
                Disposition::Skip => {}
                Disposition::Inline(value) => emitter.append_inline(html, &plan.key, value),
                Disposition::Runtime => {
                    plan.value.sources(&mut |node| self.keep_source(node));
                    self.runtime_attribute(
                        plan,
                        element,
                        element_id,
                        &mut writes,
                        &mut events,
                        &mut refs,
                        &mut placeholder,
                    )?;
                }
            }
        }
        // Each event group is unshifted, so the last comes first.
        events.reverse();
        let mut operations = events;
        operations.extend(writes);
        operations.extend(refs);
        if element.flags.claim_target {
            if self.effect_slots.len() > slots_before {
                self.claims.push(element_id.to_owned());
            } else {
                operations.push(Operation::ClaimElement {
                    element: element_id.to_owned(),
                });
                self.request("claimElement");
            }
        }
        self.operations.extend(operations);
        Ok((placeholder, content))
    }

    #[allow(clippy::too_many_arguments)]
    fn runtime_attribute(
        &mut self,
        plan: &PlannedAttribute<'_>,
        element: &Element,
        element_id: &str,
        writes: &mut Vec<Operation<'p>>,
        events: &mut Vec<Operation<'p>>,
        refs: &mut Vec<Operation<'p>>,
        placeholder: &mut bool,
    ) -> Result<(), Refusal> {
        let options = self.emitter.options;
        let span = plan.span;
        let tag = element.tag.as_str();
        let (written, literal, dynamic) = match &plan.value {
            PlanValue::None => (WrittenValue::of(AttrValue::True), false, false),
            PlanValue::Literal(text) => {
                (WrittenValue::of(AttrValue::Text(text.clone())), true, false)
            }
            PlanValue::Folded(folded, source, written) => {
                let literal = matches!(folded, Confident::Str(_) | Confident::Num(_));
                let value = if *written {
                    AttrValue::Source(*source)
                } else {
                    AttrValue::Folded((*folded).clone(), *source)
                };
                (WrittenValue::of(value), literal, false)
            }
            PlanValue::Slot(AttrSlot::Ref(shape)) => {
                let operation = self.ref_operation(shape, element_id);
                refs.push(operation);
                return Ok(());
            }
            PlanValue::Slot(AttrSlot::Event { handler, .. }) => {
                let solid_plan::PlanExpr::Source(value) = &handler.value else {
                    unreachable!("handlers come from source");
                };
                // The elements after a bound handler's data are dropped.
                if let Some(extra) = handler.bound.and_then(|bound| bound.extra) {
                    self.cx
                        .layout
                        .dropped
                        .push_tail(self.cx.extents, extra, value.0);
                }
                let event = plan.key[2..].to_ascii_lowercase();
                let strict = |plain: bool| options.dev && !plain;
                let delegated = options.delegate_events
                    && (is_delegated_event(&event) || options.delegated_events.contains(&event));
                let form = if delegated {
                    // The server-rendered DOM may have seen the event before hydration.
                    if options.hydratable {
                        self.replay_events = true;
                    }
                    if !self.cx.layout.delegated_events.contains(&event) {
                        self.cx.layout.delegated_events.push(event.clone());
                    }
                    self.request("delegateEvents");
                    match handler.bound {
                        Some(bound) => EventForm::DelegatedBound {
                            strict: strict(bound.handler_plain),
                            data: bound.data_plain.map(strict),
                        },
                        None if handler.resolvable => EventForm::Delegated,
                        None => {
                            self.request("addEvent");
                            EventForm::DelegatedHelper {
                                strict: strict(handler.plain),
                            }
                        }
                    }
                } else {
                    match handler.bound {
                        Some(bound) => EventForm::ListenerBound {
                            data: bound.data_plain.is_some(),
                            strict: bound.data_plain.is_none() && strict(bound.handler_plain),
                        },
                        None if handler.resolvable => EventForm::Listener,
                        None => {
                            self.request("addEvent");
                            EventForm::Helper {
                                strict: strict(handler.plain),
                            }
                        }
                    }
                };
                let wraps = match form {
                    EventForm::DelegatedBound { strict, data } => strict || data == Some(true),
                    EventForm::DelegatedHelper { strict }
                    | EventForm::ListenerBound { strict, .. }
                    | EventForm::Helper { strict } => strict,
                    EventForm::Delegated | EventForm::Listener => false,
                };
                if wraps {
                    self.request("strictHandler");
                }
                events.push(Operation::Event(EventCall {
                    span,
                    element: element_id.to_owned(),
                    event,
                    value: *value,
                    form,
                }));
                return Ok(());
            }
            PlanValue::Slot(AttrSlot::Inline { .. } | AttrSlot::Children(_)) => {
                unreachable!("inline slots plan as values, children attributes not at all")
            }
            PlanValue::Slot(AttrSlot::Write {
                value,
                dynamic,
                confident,
                fresh,
                called_function,
                ..
            }) => {
                let solid_plan::PlanExpr::Source(value) = value else {
                    unreachable!("writes come from source");
                };
                let class_or_style = plan.key == "class" || plan.key == "style";
                let dynamic = options.effect_wrapper.is_some()
                    && !plan.marked
                    && (*dynamic || (class_or_style && !confident));
                let value = WrittenValue {
                    value: AttrValue::Source(*value),
                    fresh: *fresh,
                    called: *called_function,
                    ..WrittenValue::default()
                };
                (value, false, dynamic)
            }
            PlanValue::Object { .. } | PlanValue::Part { .. } | PlanValue::NoInline(_) => {
                let class_or_style = plan.key == "class" || plan.key == "style";
                let (value, dynamic, confident) = written_value(&plan.value, span);
                let dynamic = options.effect_wrapper.is_some()
                    && !plan.marked
                    && (dynamic || (class_or_style && !confident));
                (value, false, dynamic)
            }
        };
        let checkable = element.flags.maybe_checkable;
        let synthesized = plan.synthesized;
        if dynamic {
            let target = if plan.key == "textContent" {
                // The template gets a single-space text node the effect writes into.
                let text = self.cx.names.fresh("_el$");
                self.declarations.push(Declaration {
                    name: text.clone(),
                    span,
                    init: DeclarationInit::Walk(Walk {
                        span,
                        base: element_id.to_owned(),
                        first_child: true,
                        siblings: 0,
                        check: None,
                    }),
                });
                *placeholder = true;
                text
            } else {
                element_id.to_owned()
            };
            let shape = self.emitter.write_shape(
                &plan.key,
                tag,
                true,
                false,
                checkable,
                synthesized,
                false,
            );
            self.request_write(&shape);
            let read_shallow = (plan.key == "class" || plan.key == "style") && !written.fresh;
            if read_shallow {
                self.request("readShallow");
            }
            // A class toggle reads `!!value` unless the value is a unary expression.
            let negate = synthesized == Synthesized::ClassProperty && !written.unary;
            self.effect_slots.push(EffectSlot {
                span,
                offset: plan.offset,
                element: target,
                tag: tag.to_owned(),
                key: plan.key.clone(),
                value: written.value,
                negate,
                shape,
                read_shallow,
                stateful: dom_with_state(tag, plan.key.trim_start_matches("prop:"))
                    == Some(State::Stateful),
                called_function: written.called && !negate,
            });
            return Ok(());
        }
        let shape = self.emitter.write_shape(
            &plan.key,
            tag,
            false,
            literal,
            checkable,
            synthesized,
            written.assigns_identifier,
        );
        self.request_write(&shape);
        writes.push(Operation::Write(WriteCall {
            span,
            element: element_id.to_owned(),
            shape,
            value: written.value,
        }));
        Ok(())
    }

    /// A ref, applied to the element after its writes (or its spread).
    fn ref_operation(&mut self, shape: &solid_plan::RefShape, element_id: &str) -> Operation<'p> {
        let solid_plan::PlanExpr::Source(value) = &shape.value else {
            unreachable!("refs come from source");
        };
        let ref_id = (shape.kind != RefKind::Callable).then(|| self.cx.names.fresh("_ref$"));
        let temp_ids = match shape.kind {
            RefKind::AssignableOnce { computed } => {
                solid_props::target_temp_ids(computed, |base| self.cx.names.fresh(base))
            }
            RefKind::Callable | RefKind::Assignable | RefKind::Other => Vec::new(),
        };
        self.request("ref");
        Operation::Ref(RefCall {
            span: shape.span,
            element: element_id.to_owned(),
            value: *value,
            kind: shape.kind,
            ref_id,
            temp_ids,
        })
    }

    /// An element with a spread: every attribute but `ref` goes into the props `spread`
    /// applies, and the refs follow. Nothing goes on the template, and nothing is claimed (the
    /// runtime claims after its first application).
    fn spread(&mut self, element: &'p Element, spread: &'p solid_plan::Spread, element_id: &str) {
        let options = self.emitter.options;
        self.request("spread");
        // The props may hold delegated events.
        if options.hydratable {
            self.replay_events = true;
        }
        let keys = spread
            .entries
            .iter()
            .filter_map(|entry| match entry {
                solid_plan::SpreadEntry::Prop { name, .. } => {
                    Some(match name.strip_prefix("prop:") {
                        Some(local) if dom_with_state(&element.tag, local).is_some() => {
                            local.to_owned()
                        }
                        _ => name.clone(),
                    })
                }
                solid_plan::SpreadEntry::Source { .. } | solid_plan::SpreadEntry::Key { .. } => {
                    None
                }
            })
            .collect();
        let label = options.binding_names.then(|| Label {
            name: element.tag.clone(),
            loc: options
                .location_base
                .map(|base| self.loc(base, spread.offset)),
        });
        self.operations.push(Operation::Spread(SpreadCall {
            element: element_id.to_owned(),
            spread,
            keys,
            wrap_style: !options.inline_styles,
            skip_children: element.flags.has_jsx_children,
            label,
        }));
        for slot in &element.attrs {
            if let AttrSlot::Ref(shape) = slot {
                let operation = self.ref_operation(shape, element_id);
                self.operations.push(operation);
            }
        }
    }

    fn request_write(&mut self, shape: &WriteShape) {
        let helper = match shape {
            WriteShape::Style => "style",
            WriteShape::ClassName => "className",
            WriteShape::SetProperty(_) => "setProperty",
            WriteShape::Stateful { .. } => "setStatefulProperty",
            WriteShape::SetAttributeNs { .. } => "setAttributeNS",
            WriteShape::SetAttribute(_) => "setAttribute",
            WriteShape::StyleProperty { .. } => "setStyleProperty",
            WriteShape::Data | WriteShape::Member { .. } | WriteShape::ClassToggle { .. } => {
                return;
            }
        };
        self.request(helper);
    }

    /// The root's one effect, after its children: claims at its tail under the owner captured
    /// at creation.
    pub(crate) fn effect(&mut self) {
        let owner = (!self.claims.is_empty()).then(|| {
            let owner = self.cx.names.fresh("_o$");
            self.declarations.push(Declaration {
                name: owner.clone(),
                span: SPAN,
                init: DeclarationInit::Owner,
            });
            self.request("getOwner");
            owner
        });
        if self.effect_slots.is_empty() {
            return;
        }
        let options = self.emitter.options;
        let effect = options
            .effect_wrapper
            .expect("dynamic slots need an effect");
        self.request_as("effect", effect);
        if !self.claims.is_empty() {
            self.request("claimElement");
        }
        let slots = std::mem::take(&mut self.effect_slots);
        if slots.len() > 1 && slots.iter().any(|slot| slot.stateful) {
            self.request("heldRead");
        }
        let label = options.binding_names.then(|| Label {
            name: slots
                .iter()
                .map(|slot| {
                    let key = slot
                        .key
                        .strip_prefix("prop:")
                        .filter(|local| dom_with_state(&slot.tag, local).is_some());
                    format!("{}.{}", slot.tag, key.unwrap_or(&slot.key))
                })
                .collect::<Vec<_>>()
                .join(", "),
            loc: options
                .location_base
                .map(|base| self.loc(base, slots[0].offset)),
        });
        self.operations.push(Operation::Effect(EffectCall {
            span: slots[0].span,
            local: format!("_${effect}"),
            slots,
            claims: std::mem::take(&mut self.claims),
            owner,
            label,
        }));
    }
}

/// A runtime value and what its expression is, for how it is read.
#[derive(Default)]
struct WrittenValue {
    value: AttrValue,
    /// A literal that cannot hold a proxy (no `readShallow`).
    fresh: bool,
    /// A zero-argument call of a function expression.
    called: bool,
    /// A unary expression.
    unary: bool,
    /// `name = value`.
    assigns_identifier: bool,
}

impl WrittenValue {
    fn of(value: AttrValue) -> Self {
        Self {
            value,
            ..Self::default()
        }
    }
}

/// The value an object, a split property or a wrapped style writes, whether it reads something
/// reactive, and whether it evaluates at compile time.
fn written_value(value: &PlanValue<'_>, span: Span) -> (WrittenValue, bool, bool) {
    match value {
        PlanValue::Object {
            slot,
            object,
            container,
            keep,
        } => {
            let AttrSlot::Write { dynamic, .. } = slot else {
                unreachable!("objects are writes");
            };
            // What is left of an object reads what its properties read.
            let mut dynamic = keep.is_none() && *dynamic;
            let mut confident = true;
            let mut folds = Vec::new();
            for index in kept(object, keep) {
                let property = &object.properties[index as usize];
                let (key_confident, key_dynamic) = match property.key {
                    ObjectKey::Spread => (false, true),
                    ObjectKey::Computed { confident, dynamic } => (confident, dynamic),
                    ObjectKey::Static { .. } | ObjectKey::Unnamed { .. } => (true, false),
                };
                confident &= key_confident && property.evaluated.is_some();
                dynamic |= keep.is_some() && (key_dynamic || property.dynamic);
                if let Some(fold) = &property.fold {
                    folds.push((index, fold.clone()));
                }
            }
            let value = AttrValue::Object {
                source: *container,
                keep: keep.clone(),
                folds,
            };
            let written = WrittenValue {
                value,
                fresh: true,
                ..WrittenValue::default()
            };
            (written, dynamic, confident)
        }
        PlanValue::Part {
            property,
            container,
        } => {
            let written = WrittenValue {
                value: AttrValue::Part {
                    container: *container,
                    value: property.value,
                    fold: property.fold.clone(),
                },
                fresh: false,
                called: property.called_function && property.fold.is_none(),
                unary: property.unary && property.fold.is_none(),
                assigns_identifier: property.assigns_identifier && property.fold.is_none(),
            };
            (written, property.dynamic, property.evaluated.is_some())
        }
        PlanValue::NoInline(inner) => {
            let inner = match &**inner {
                PlanValue::Literal(text) => AttrValue::Text(text.clone()),
                PlanValue::Folded(_, source, true) => AttrValue::Source(*source),
                PlanValue::Folded(folded, source, false) => {
                    AttrValue::Folded((*folded).clone(), *source)
                }
                PlanValue::Slot(AttrSlot::Write {
                    value: solid_plan::PlanExpr::Source(source),
                    ..
                }) => AttrValue::Source(*source),
                inner @ PlanValue::Object { .. } => written_value(inner, span).0.value,
                PlanValue::None
                | PlanValue::Slot(_)
                | PlanValue::Part { .. }
                | PlanValue::NoInline(_) => unreachable!("a style value"),
            };
            // The arrow called in place reads as a call: dynamic, never confident.
            let written = WrittenValue {
                value: AttrValue::NoInline(Box::new(inner), span),
                called: true,
                ..WrittenValue::default()
            };
            (written, true, false)
        }
        PlanValue::None | PlanValue::Literal(_) | PlanValue::Folded(..) | PlanValue::Slot(_) => {
            unreachable!("planned values only")
        }
    }
}

fn namespace(prefix: &str) -> Option<&'static str> {
    match prefix {
        "svg" => Some("http://www.w3.org/2000/svg"),
        "mathml" => Some("http://www.w3.org/1998/Math/MathML"),
        "xlink" => Some("http://www.w3.org/1999/xlink"),
        "xml" => Some("http://www.w3.org/XML/1998/namespace"),
        _ => None,
    }
}

fn is_delegated_event(name: &str) -> bool {
    matches!(
        name,
        "beforeinput"
            | "click"
            | "dblclick"
            | "contextmenu"
            | "focusin"
            | "focusout"
            | "input"
            | "keydown"
            | "keyup"
            | "mousedown"
            | "mousemove"
            | "mouseout"
            | "mouseover"
            | "mouseup"
            | "pointerdown"
            | "pointermove"
            | "pointerout"
            | "pointerover"
            | "pointerup"
            | "touchend"
            | "touchmove"
            | "touchstart"
    )
}

impl solid_html::NamedAttribute for PlannedAttribute<'_> {
    fn key(&self) -> &str {
        &self.key
    }

    fn set_key(&mut self, key: String) {
        self.key = key;
    }

    fn literal(&self) -> solid_html::Literal {
        let (literal, null) = match &self.value {
            PlanValue::None | PlanValue::Literal(_) | PlanValue::Folded(..) => (true, false),
            PlanValue::Slot(AttrSlot::Write { null, .. }) => (*null, *null),
            PlanValue::Slot(_)
            | PlanValue::Object { .. }
            | PlanValue::Part { .. }
            | PlanValue::NoInline(_) => (false, false),
        };
        solid_html::Literal { literal, null }
    }
}

/// The markup of a textarea's literal default value, which Babel makes its one child (a string
/// as JSX text: escaped, then trimmed as JSX text; a number or string folded as a static
/// expression), dropping its children (a promoted `children` attribute too: the roots in them
/// are never lowered). A bare or boolean value is a boolean child, which renders nothing.
fn textarea_content(element: &Element, value: &PlannedAttribute<'_>) -> Result<String, Refusal> {
    Ok(match &value.value {
        PlanValue::Literal(text) => {
            escape_text(&solid_plan::text::trim_jsx_text(&escape_text_value(text)))
        }
        PlanValue::Folded(Confident::Str(text), ..) => escape_text_value(text),
        PlanValue::Folded(Confident::Num(number), ..) => {
            escape_text_value(&solid_semantic::static_value::format_number(*number))
        }
        PlanValue::None | PlanValue::Folded(Confident::Bool(_), ..) => String::new(),
        PlanValue::Slot(_)
        | PlanValue::Object { .. }
        | PlanValue::Part { .. }
        | PlanValue::NoInline(_) => {
            return Err(Unsupported::internal(element.span, "textarea value not folded").into());
        }
    })
}

/// `inlineStyles: false`: every `style` value is wrapped in an arrow called in place, so the
/// passes below leave it whole; the wrap drops a static marker.
fn wrap_styles_for_no_inline(plans: &mut [PlannedAttribute<'_>]) {
    for plan in plans.iter_mut().filter(|plan| plan.key == "style") {
        if matches!(plan.value, PlanValue::None) {
            continue;
        }
        let value = std::mem::replace(&mut plan.value, PlanValue::None);
        plan.value = PlanValue::NoInline(Box::new(value));
        plan.marked = false;
    }
}

/// The properties of an object value still in it, as indices.
fn kept<'k>(object: &ObjectValue, keep: &'k Option<Vec<u32>>) -> impl Iterator<Item = u32> + 'k {
    let all = 0..object.properties.len() as u32;
    let (some, none) = match keep {
        Some(keep) => (Some(keep.iter().copied()), None),
        None => (None, Some(all)),
    };
    some.into_iter().flatten().chain(none.into_iter().flatten())
}

/// String styles and the static properties of style objects merge into one `style`, appended
/// last; what is left of an object stays in place.
fn merge_static_styles(plans: &mut Vec<PlannedAttribute<'_>>) {
    let mut inlined = String::new();
    plans.retain_mut(|plan| {
        if plan.key != "style" {
            return true;
        }
        match &mut plan.value {
            PlanValue::Literal(text) => {
                inlined.push_str(text.trim_end_matches(';'));
                inlined.push(';');
                false
            }
            PlanValue::Object { object, keep, .. } => {
                let mut retained = Vec::new();
                for index in kept(object, keep) {
                    let property = &object.properties[index as usize];
                    let ObjectKey::Static { name, .. } = &property.key else {
                        retained.push(index);
                        continue;
                    };
                    if property.nullish {
                        continue;
                    }
                    match &property.evaluated {
                        Some(ConfidentValue::Str(text)) => {
                            inlined.push_str(&format!("{name}:{text};"));
                        }
                        Some(ConfidentValue::Num(value)) => inlined.push_str(&format!(
                            "{name}:{};",
                            solid_semantic::static_value::format_number(*value)
                        )),
                        _ => retained.push(index),
                    }
                }
                if retained.is_empty() {
                    return false;
                }
                *keep = Some(retained);
                true
            }
            PlanValue::None
            | PlanValue::Folded(..)
            | PlanValue::Slot(_)
            | PlanValue::Part { .. }
            | PlanValue::NoInline(_) => true,
        }
    });
    if !inlined.is_empty() {
        plans.push(PlannedAttribute {
            key: "style".to_owned(),
            value: PlanValue::Literal(inlined.trim_end_matches(';').to_owned()),
            span: SPAN,
            offset: 0,
            synthesized: Synthesized::No,
            marked: false,
        });
    }
}

/// The first spread-free style object splits into `style:name` properties
/// (`setStyleProperty`); properties without a static key stay in the object.
fn split_style_object(plans: &mut Vec<PlannedAttribute<'_>>) {
    let Some(index) = plans.iter().position(|plan| {
        plan.key == "style"
            && matches!(&plan.value, PlanValue::Object { object, keep, .. }
                if kept(object, keep).all(|i| object.properties[i as usize].key != ObjectKey::Spread))
    }) else {
        return;
    };
    let plan = &plans[index];
    let PlanValue::Object {
        object,
        keep,
        container,
        ..
    } = &plan.value
    else {
        unreachable!("found as an object");
    };
    let (object, container) = (*object, *container);
    let mut split = Vec::new();
    let mut retained = Vec::new();
    for property_index in kept(object, keep) {
        let property = &object.properties[property_index as usize];
        let ObjectKey::Static { name, .. } = &property.key else {
            retained.push(property_index);
            continue;
        };
        split.push(PlannedAttribute {
            key: format!("style:{name}"),
            value: PlanValue::Part {
                property,
                container,
            },
            span: property.span,
            offset: plan.offset,
            synthesized: Synthesized::StyleProperty,
            marked: plan.marked || property.marked,
        });
    }
    if retained.is_empty() {
        plans.splice(index..=index, split);
    } else {
        if let PlanValue::Object { keep, .. } = &mut plans[index].value {
            *keep = Some(retained);
        }
        plans.splice(index + 1..index + 1, split);
    }
}

/// `class={["a", { b: c }]}` becomes `class="a"` and `class={{ b: c }}`, unless a key could
/// clash with the strings.
fn split_class_array(plans: &mut Vec<PlannedAttribute<'_>>) {
    // After dedupe there is one `class` at most.
    let Some(index) = plans.iter().position(|plan| {
        plan.key == "class"
            && matches!(
                plan.value,
                PlanValue::Slot(AttrSlot::Write {
                    class_array: Some(_),
                    ..
                })
            )
    }) else {
        return;
    };
    let PlanValue::Slot(
        slot @ AttrSlot::Write {
            class_array: Some(array),
            value: solid_plan::PlanExpr::Source(container),
            ..
        },
    ) = &plans[index].value
    else {
        return;
    };
    let (slot, array, container) = (*slot, &**array, *container);
    let classes: Vec<&str> = array
        .strings
        .iter()
        .flat_map(|class| class.split_whitespace())
        .collect();
    let conflicting = array
        .object
        .properties
        .iter()
        .any(|property| match &property.key {
            ObjectKey::Static { name, .. } => {
                name.contains(' ') || name.contains(':') || classes.contains(&name.as_str())
            }
            ObjectKey::Unnamed { .. } | ObjectKey::Computed { .. } | ObjectKey::Spread => true,
        });
    if conflicting {
        return;
    }
    let plan = &mut plans[index];
    plan.value = PlanValue::Literal(array.strings.join(" "));
    let object = PlannedAttribute {
        key: "class".to_owned(),
        value: PlanValue::Object {
            slot,
            object: &array.object,
            container,
            keep: None,
        },
        span: plan.span,
        offset: plan.offset,
        synthesized: Synthesized::No,
        marked: plan.marked,
    };
    plans.insert(index + 1, object);
}

/// The first class object whose keys are all static (string keys without spaces or colons)
/// splits per property: a confident truthy value becomes a static class, a falsy one goes, the
/// rest become `class:name` toggles. A key with no text (a BigInt) leaves the object whole.
fn split_class_list(plans: &mut Vec<PlannedAttribute<'_>>) {
    let Some(index) = plans.iter().position(|plan| {
        plan.key == "class"
            && matches!(&plan.value, PlanValue::Object { object, keep, .. }
                if kept(object, keep).all(|i| match &object.properties[i as usize].key {
                    ObjectKey::Spread | ObjectKey::Computed { .. } => false,
                    ObjectKey::Static { name, quoted: true } => !name.contains(' ') && !name.contains(':'),
                    ObjectKey::Unnamed { .. } => false,
                    ObjectKey::Static { quoted: false, .. } => true,
                }))
    }) else {
        return;
    };
    let plan = &plans[index];
    let PlanValue::Object {
        object,
        keep,
        container,
        ..
    } = &plan.value
    else {
        unreachable!("found as an object");
    };
    let (object, container) = (*object, *container);
    let mut split = Vec::new();
    for property_index in kept(object, keep) {
        let property = &object.properties[property_index as usize];
        let ObjectKey::Static { name, .. } = &property.key else {
            continue;
        };
        let marked = plan.marked || property.marked;
        match &property.evaluated {
            Some(value) => {
                if value.truthy() {
                    split.push(PlannedAttribute {
                        key: "class".to_owned(),
                        value: PlanValue::Literal(name.clone()),
                        span: property.span,
                        offset: plan.offset,
                        synthesized: Synthesized::No,
                        marked,
                    });
                }
            }
            None => split.push(PlannedAttribute {
                key: format!("class:{name}"),
                value: PlanValue::Part {
                    property,
                    container,
                },
                span: property.span,
                offset: plan.offset,
                synthesized: Synthesized::ClassProperty,
                marked,
            }),
        }
    }
    plans.splice(index..=index, split);
}

/// Several `class` attributes join into the first. Only static ones can be left by now.
fn combine_class_attributes(
    plans: &mut Vec<PlannedAttribute<'_>>,
    span: Span,
) -> Result<(), Refusal> {
    let classes: Vec<usize> = plans
        .iter()
        .enumerate()
        .filter(|(_, plan)| plan.key == "class")
        .map(|(index, _)| index)
        .collect();
    if classes.len() < 2 {
        return Ok(());
    }
    let mut joined = String::new();
    for (position, &index) in classes.iter().enumerate() {
        match &plans[index].value {
            PlanValue::Literal(text) => joined.push_str(text),
            PlanValue::None => {}
            PlanValue::Folded(..)
            | PlanValue::Slot(_)
            | PlanValue::Object { .. }
            | PlanValue::Part { .. }
            | PlanValue::NoInline(_) => {
                return Err(Unsupported::internal(span, "dynamic class combination").into());
            }
        }
        if position + 1 < classes.len() {
            joined.push(' ');
        }
    }
    plans[classes[0]].value = PlanValue::Literal(joined);
    for &index in classes[1..].iter().rev() {
        plans.remove(index);
    }
    Ok(())
}

/// Babel's `getNumberedId`: short keys for a shared effect's values, skipping reserved words.
pub(crate) fn numbered_id(mut number: usize) -> String {
    const CHARS: &[u8] = b"etaoinshrdlucwmfygpbTAOISWCBvkxjqzPHFMDRELNGUKVYJQZX_$";
    const RESERVED: &[&str] = &[
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "debugger",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "false",
        "finally",
        "for",
        "function",
        "if",
        "import",
        "in",
        "instanceof",
        "new",
        "null",
        "return",
        "super",
        "switch",
        "this",
        "throw",
        "true",
        "try",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
        "let",
        "static",
        "implements",
        "interface",
        "package",
        "private",
        "protected",
        "public",
        "await",
    ];
    let mut reserved: Vec<usize> = RESERVED
        .iter()
        .filter_map(|word| {
            let mut value = 0usize;
            for byte in word.bytes() {
                let index = CHARS.iter().position(|candidate| *candidate == byte)?;
                value = value * CHARS.len() + index;
            }
            Some(value)
        })
        .collect();
    reserved.sort_unstable();
    for index in reserved {
        if index <= number {
            number += 1;
        } else {
            break;
        }
    }
    let mut out = Vec::new();
    loop {
        out.insert(0, CHARS[number % CHARS.len()]);
        number /= CHARS.len();
        if number == 0 {
            break;
        }
    }
    String::from_utf8(out).expect("numbered ids are ASCII")
}
