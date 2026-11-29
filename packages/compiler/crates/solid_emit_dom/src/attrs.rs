//! Attributes: the DOM attribute planning, what the template carries, and what is written at
//! runtime (once, in the root's effect, as an event handler or as a ref).

use oxc_span::{SPAN, Span};
use solid_plan::{AttrSlot, Confident, Element, ExprRef, InlineValue, RefKind, Unsupported};

use crate::html::*;
use crate::lower::Lowering;
use crate::{
    AttrValue, Declaration, DeclarationInit, DomEmitter, EffectCall, EffectSlot, EventCall,
    EventForm, Label, Operation, RefCall, Refusal, Walk, WriteCall, WriteShape,
};

/// An attribute value as the DOM attribute planning moves it around.
enum PlanValue<'p> {
    None,
    Literal(String),
    /// A folded value, the expression it came from, and whether that was a literal.
    Folded(&'p Confident, ExprRef, bool),
    Slot(&'p AttrSlot),
}

struct PlannedAttribute<'p> {
    key: String,
    value: PlanValue<'p>,
    span: Span,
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
    /// special case for stateful properties, dedupe, and static style merging.
    fn plan_attributes<'p>(
        &self,
        element: &'p Element,
        skip_xmlns: bool,
    ) -> Result<Vec<PlannedAttribute<'p>>, Refusal> {
        let mut plans = Vec::with_capacity(element.attrs.len());
        for slot in &element.attrs {
            let (name, span, value) = match slot {
                AttrSlot::Inline {
                    name,
                    value,
                    span,
                    expression,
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
                ),
                AttrSlot::Write { name, span, .. } | AttrSlot::Event { name, span, .. } => {
                    (name, *span, PlanValue::Slot(slot))
                }
                AttrSlot::Ref(shape) => {
                    plans.push(PlannedAttribute {
                        key: "ref".to_owned(),
                        value: PlanValue::Slot(slot),
                        span: shape.span,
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
        Ok(plans)
    }

    fn disposition(&self, plan: &PlannedAttribute<'_>, tag: &str) -> Disposition {
        let reserved = plan.key.starts_with("prop:");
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
            PlanValue::Literal(_) | PlanValue::Folded(..) | PlanValue::Slot(_) => {
                Disposition::Runtime
            }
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

    /// The attributes of an element inlined into its parent's template; `false` when one is
    /// written at runtime (the element then needs its own reference).
    pub(crate) fn static_attributes(
        &self,
        element: &Element,
        html: &mut String,
    ) -> Result<bool, Refusal> {
        let plans = self.plan_attributes(element, false)?;
        let mut pending = Vec::with_capacity(plans.len());
        for plan in &plans {
            match self.disposition(plan, &element.tag) {
                Disposition::Skip => {}
                Disposition::Inline(value) => pending.push((&plan.key, value)),
                Disposition::Runtime => return Ok(false),
            }
        }
        for (key, value) in pending {
            self.append_inline(html, key, value);
        }
        Ok(true)
    }

    /// Babel's `setAttr`: how one write compiles.
    fn write_shape(
        &self,
        key: &str,
        tag: &str,
        dynamic: bool,
        literal: bool,
        checkable: bool,
    ) -> WriteShape {
        let (name, prop) = match key.split_once(':') {
            Some(("prop", rest)) if !rest.is_empty() => (rest, true),
            _ => (key, false),
        };
        if name == "style" {
            return WriteShape::Style;
        }
        if name == "class" {
            return WriteShape::ClassName;
        }
        if dynamic && name == "textContent" {
            return WriteShape::Data;
        }
        let state = dom_with_state(tag, name);
        if is_child_property(name) || prop || state.is_some() {
            // `<select value>` waits for its options, and a checkable input's nullish value
            // removes the attribute: both go through the runtime.
            if (name == "value" && tag == "select")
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

impl<'p> Lowering<'_, '_, '_, '_, 'p> {
    /// The attributes of an element with its own reference: the template's, then its runtime
    /// writes in legacy's order (event handlers, last first; writes; refs; the element claim).
    /// Returns whether a dynamic `textContent` needs a placeholder text node.
    pub(crate) fn element_attributes(
        &mut self,
        element: &Element,
        element_id: &str,
        skip_xmlns: bool,
        html: &mut String,
    ) -> Result<bool, Refusal> {
        let emitter = self.emitter;
        let plans = emitter.plan_attributes(element, skip_xmlns)?;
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
                Disposition::Runtime => self.runtime_attribute(
                    plan,
                    element,
                    element_id,
                    &mut writes,
                    &mut events,
                    &mut refs,
                    &mut placeholder,
                )?,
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
        Ok(placeholder)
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
        let mut called = false;
        let (value, literal, dynamic) = match &plan.value {
            PlanValue::None => (AttrValue::True, false, false),
            PlanValue::Literal(text) => (AttrValue::Text(text.clone()), true, false),
            PlanValue::Folded(folded, source, written) => {
                let literal = matches!(folded, Confident::Str(_) | Confident::Num(_));
                let value = if *written {
                    AttrValue::Source(*source)
                } else {
                    AttrValue::Folded((*folded).clone(), *source)
                };
                (value, literal, false)
            }
            PlanValue::Slot(AttrSlot::Ref(shape)) => {
                let solid_plan::PlanExpr::Source(value) = &shape.value else {
                    unreachable!("refs come from source");
                };
                let ref_id = (shape.kind != RefKind::Callable).then(|| self.names.fresh("_ref$"));
                self.request("ref");
                refs.push(Operation::Ref(RefCall {
                    span,
                    element: element_id.to_owned(),
                    value: *value,
                    kind: shape.kind,
                    ref_id,
                }));
                return Ok(());
            }
            PlanValue::Slot(AttrSlot::Event { handler, .. }) => {
                let solid_plan::PlanExpr::Source(value) = &handler.value else {
                    unreachable!("handlers come from source");
                };
                let event = plan.key[2..].to_ascii_lowercase();
                let strict = |plain: bool| options.dev && !plain;
                let delegated = options.delegate_events
                    && (is_delegated_event(&event) || options.delegated_events.contains(&event));
                let form = if delegated {
                    if !self.delegated_events.contains(&event) {
                        self.delegated_events.push(event.clone());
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
            PlanValue::Slot(AttrSlot::Inline { .. }) => {
                unreachable!("inline slots plan as values")
            }
            PlanValue::Slot(AttrSlot::Write {
                value,
                dynamic,
                marked,
                confident,
                called_function,
                ..
            }) => {
                called = *called_function;
                let solid_plan::PlanExpr::Source(value) = value else {
                    unreachable!("writes come from source");
                };
                let class_or_style = plan.key == "class" || plan.key == "style";
                let dynamic = options.effect_wrapper.is_some()
                    && !marked
                    && (*dynamic || (class_or_style && !confident));
                (AttrValue::Source(*value), false, dynamic)
            }
        };
        let checkable = element.flags.maybe_checkable;
        if dynamic {
            let AttrValue::Source(source) = value else {
                unreachable!("only a source expression is dynamic");
            };
            let target = if plan.key == "textContent" {
                // The template gets a single-space text node the effect writes into.
                let text = self.names.fresh("_el$");
                self.declarations.push(Declaration {
                    name: text.clone(),
                    span,
                    init: DeclarationInit::Walk(Walk {
                        span,
                        base: element_id.to_owned(),
                        first_child: true,
                        siblings: 0,
                    }),
                });
                *placeholder = true;
                text
            } else {
                element_id.to_owned()
            };
            let shape = self
                .emitter
                .write_shape(&plan.key, tag, true, false, checkable);
            self.request_write(&shape);
            let fresh = matches!(
                &plan.value,
                PlanValue::Slot(AttrSlot::Write { fresh: true, .. })
            );
            let read_shallow = (plan.key == "class" || plan.key == "style") && !fresh;
            if read_shallow {
                self.request("readShallow");
            }
            self.effect_slots.push(EffectSlot {
                span,
                element: target,
                tag: tag.to_owned(),
                key: plan.key.clone(),
                value: source,
                shape,
                read_shallow,
                stateful: dom_with_state(tag, plan.key.trim_start_matches("prop:"))
                    == Some(State::Stateful),
                called_function: called,
            });
            return Ok(());
        }
        let shape = self
            .emitter
            .write_shape(&plan.key, tag, false, literal, checkable);
        self.request_write(&shape);
        writes.push(Operation::Write(WriteCall {
            span,
            element: element_id.to_owned(),
            shape,
            value,
        }));
        Ok(())
    }

    fn request_write(&mut self, shape: &WriteShape) {
        let helper = match shape {
            WriteShape::Style => "style",
            WriteShape::ClassName => "className",
            WriteShape::SetProperty(_) => "setProperty",
            WriteShape::Stateful { .. } => "setStatefulProperty",
            WriteShape::SetAttributeNs { .. } => "setAttributeNS",
            WriteShape::SetAttribute(_) => "setAttribute",
            WriteShape::Data | WriteShape::Member { .. } => return,
        };
        self.request(helper);
    }

    /// The root's one effect, after its children: claims at its tail under the owner captured
    /// at creation.
    pub(crate) fn effect(&mut self) {
        let owner = (!self.claims.is_empty()).then(|| {
            let owner = self.names.fresh("_o$");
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
        self.imports.request(
            crate::helper_rank("effect"),
            options.module_name,
            effect,
            &format!("_${effect}"),
        );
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
            loc: options.location_base.map(|base| {
                let (line, column) =
                    solid_kernel::location::line_column(self.source, slots[0].span.start);
                format!("{base}:{line}:{}", column + 1)
            }),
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

/// Stateful DOM properties and their locked `default` forms.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Stateful,
    Locked,
}

pub(crate) fn dom_with_state(tag: &str, name: &str) -> Option<State> {
    match tag.to_ascii_uppercase().as_str() {
        "INPUT" => match name {
            "value" | "checked" => Some(State::Stateful),
            "defaultValue" | "defaultChecked" => Some(State::Locked),
            _ => None,
        },
        "SELECT" => (name == "value").then_some(State::Stateful),
        "OPTION" => match name {
            "value" | "selected" => Some(State::Stateful),
            "defaultSelected" => Some(State::Locked),
            _ => None,
        },
        "TEXTAREA" => match name {
            "value" => Some(State::Stateful),
            "defaultValue" => Some(State::Locked),
            _ => None,
        },
        "VIDEO" | "AUDIO" => match name {
            "muted" => Some(State::Stateful),
            "defaultMuted" => Some(State::Locked),
            _ => None,
        },
        _ => None,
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

/// The special case for stateful properties (`input.value`, `video.muted`, ...): a literal
/// default stays an attribute, renamed from its `default` form; anything else becomes a `prop:`
/// write. A literal textarea value becomes its content, which is unsupported.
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
        let (literal, null) = match &plans[index].value {
            PlanValue::None | PlanValue::Literal(_) | PlanValue::Folded(..) => (true, false),
            PlanValue::Slot(AttrSlot::Write { null, .. }) => (*null, *null),
            PlanValue::Slot(_) => (false, false),
        };
        let default_key = format!("default{}{}", property[..1].to_uppercase(), &property[1..]);
        let is_default =
            property.contains("default") || !present.iter().any(|(other, _)| *other == default_key);
        let attribute = property.replace("default", "").to_lowercase();
        if is_default && upper == "TEXTAREA" && attribute == "value" && !null && literal {
            return Err(Unsupported::new(span, "textarea value").into());
        }
        if is_default && literal {
            if property != attribute {
                plans[index].key = attribute;
            }
        } else {
            plans[index].key = format!("prop:{property}");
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

/// String `style` attributes merge into one, appended last; any other style stays in place.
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
            span: SPAN,
        });
    }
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
