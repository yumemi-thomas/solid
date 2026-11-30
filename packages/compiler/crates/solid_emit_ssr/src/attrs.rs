//! Attributes: SSR's attribute planning (Babel's shared preprocessing with `willBeSSR`), and
//! what each planned attribute writes into the template (`transformAttributes`).

use oxc_span::Span;
use solid_plan::{AttrSlot, Confident, Element, InlineValue, ObjectKey, PlanExpr, Unsupported};
use solid_semantic::static_value::format_number;

use crate::lower::Lowering;
use crate::template::Parts;
use crate::{Attribute, AttributeForm, Init, LinkEntry, OptionArgument, Refusal};

/// An attribute after the SSR planning.
pub(crate) struct Planned<'p> {
    pub(crate) key: String,
    pub(crate) value: Value<'p>,
    #[allow(dead_code)]
    pub(crate) span: Span,
}

pub(crate) enum Value<'p> {
    /// Written without a value.
    Bare,
    /// A string attribute, entities decoded.
    Text(&'p str),
    /// A literal, or an expression folded to one.
    Folded(&'p Confident),
    /// Anything else: written, dropped or turned into a hole at runtime.
    Runtime(&'p AttrSlot),
}

impl solid_html::NamedAttribute for Planned<'_> {
    fn key(&self) -> &str {
        &self.key
    }

    fn set_key(&mut self, key: String) {
        self.key = key;
    }

    fn literal(&self) -> solid_html::Literal {
        let (literal, null) = match &self.value {
            Value::Bare | Value::Text(_) | Value::Folded(_) => (true, false),
            Value::Runtime(AttrSlot::Write { null, .. }) => (*null, *null),
            Value::Runtime(
                AttrSlot::Event { .. }
                | AttrSlot::Ref(_)
                | AttrSlot::Inline { .. }
                | AttrSlot::Children(_),
            ) => (false, false),
        };
        solid_html::Literal { literal, null }
    }
}

/// The SSR attribute planning: `$key` becomes `_key` (server markup identity), the stateful
/// properties' special case renames every default to its attribute (a textarea's default is
/// its content, taken out), then the last attribute of a name wins. No style or class
/// splitting. Also whether the element is a link-claim anchor. The slots at the indexes `bound`
/// (a bound select's `value` attributes; the last is the value read) are not planned at all.
#[allow(clippy::type_complexity)]
pub(crate) fn plan<'e>(
    element: &'e Element,
    bound: &[usize],
) -> Result<(Vec<Planned<'e>>, bool, Option<Planned<'e>>), Refusal> {
    let mut attributes = Vec::with_capacity(element.attrs.len());
    for (index, slot) in element.attrs.iter().enumerate() {
        let (key, span, value) = match slot {
            AttrSlot::Inline {
                name, value, span, ..
            } => (
                name.as_str(),
                *span,
                match value {
                    InlineValue::Bare => Value::Bare,
                    InlineValue::Text(text) => Value::Text(text),
                    InlineValue::Folded(folded) => Value::Folded(folded),
                },
            ),
            AttrSlot::Write { name, span, .. } | AttrSlot::Event { name, span, .. } => {
                (name.as_str(), *span, Value::Runtime(slot))
            }
            AttrSlot::Ref(shape) => ("ref", shape.span, Value::Runtime(slot)),
            AttrSlot::Children(children) => (
                "children",
                children.span,
                match &children.folded {
                    Some(InlineValue::Text(text)) => Value::Text(text),
                    Some(InlineValue::Folded(folded)) => Value::Folded(folded),
                    Some(InlineValue::Bare) | None => Value::Runtime(slot),
                },
            ),
        };
        if bound.contains(&index) {
            // Legacy folds an object's values into `_$ssrSelect`'s argument.
            if bound.last() == Some(&index)
                && let AttrSlot::Write {
                    object: Some(object),
                    ..
                } = slot
                && object.folds()
            {
                return Err(Unsupported::new(span, "SSR folded select value").into());
            }
            continue;
        }
        let key = if key == "$key" { "_key" } else { key };
        attributes.push(Planned {
            key: key.to_owned(),
            value,
            span,
        });
    }
    let content = solid_html::special_case_properties(&element.tag, &mut attributes, true)
        .map(|index| attributes.remove(index));
    solid_html::dedupe(&mut attributes);
    let link_claim = element.tag == "a" && is_link_claim_candidate(&attributes);
    Ok((attributes, link_claim, content))
}

/// What an element's child properties (`innerHTML`, `textContent`, `innerText`, `children`)
/// make of its content (Babel's SSR `transformAttributes`): the last one with a value is the
/// content when the element has no JSX children, and any `innerHTML` leaves the children
/// unescaped.
#[derive(Default)]
pub(crate) struct Content<'p> {
    pub(crate) last: Option<ChildProperty<'p>>,
    pub(crate) raw: bool,
}

/// A child property with a value.
pub(crate) struct ChildProperty<'p> {
    pub(crate) key: ChildKey,
    pub(crate) value: ChildPropertyValue<'p>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChildKey {
    InnerHtml,
    TextContent,
    InnerText,
    Children,
}

pub(crate) enum ChildPropertyValue<'p> {
    Text(&'p str),
    Folded(&'p Confident),
    /// Written at runtime: the value planned as a child, whether it evaluates to `null` or
    /// `undefined` at compile time, and the value as an object literal (folded when written).
    Hole(
        &'p solid_plan::Insert,
        bool,
        Option<&'p solid_plan::ObjectValue>,
    ),
}

impl<'p> Content<'p> {
    fn record(&mut self, tag: &str, key: &str, value: ChildPropertyValue<'p>) {
        let key = match key {
            "innerHTML" => ChildKey::InnerHtml,
            "textContent" => ChildKey::TextContent,
            "innerText" => ChildKey::InnerText,
            _ => ChildKey::Children,
        };
        // A void element has no content; its `children` is dropped.
        if key == ChildKey::Children && solid_html::is_void_element(tag) {
            return;
        }
        self.raw |= key == ChildKey::InnerHtml;
        self.last = Some(ChildProperty { key, value });
    }
}

/// An option's `_$ssrOption` hole (Babel's `optionHole`), and whether it reads something at
/// runtime (then a groupable thunk): its value is its `value` attribute (a string as written, an
/// expression's static text, else a copy of it) or its text, its own `selected` a `1` or a copy;
/// `None` for an option whose value the markup does not tell.
pub(crate) fn option<'p>(
    lowering: &mut Lowering<'_, '_, '_, '_, 'p>,
    span: Span,
    value: &'p solid_plan::OptionValue,
    selected: Option<&'p solid_plan::SelectionValue>,
    select: Option<&str>,
) -> Option<(Attribute<'p>, bool)> {
    use solid_plan::{OptionValue, SelectionValue};
    let mut dynamic = false;
    let mut copy = |value: solid_plan::ExprRef| {
        dynamic = true;
        OptionArgument::Copy(value)
    };
    let value = match value {
        OptionValue::Attribute(SelectionValue::Bare) => OptionArgument::Text(String::new()),
        OptionValue::Attribute(SelectionValue::Text { text, .. }) | OptionValue::Text(text) => {
            OptionArgument::Text(text.clone())
        }
        OptionValue::Attribute(SelectionValue::Expression {
            folded: Some(folded),
            ..
        }) => OptionArgument::Text(folded.clone().into_text()),
        OptionValue::Attribute(SelectionValue::Expression { value, .. })
        | OptionValue::Child(value) => copy(*value),
        OptionValue::Attribute(SelectionValue::Empty) => unreachable!("an empty value is skipped"),
        OptionValue::Unknown => return None,
    };
    let own = match selected {
        None
        | Some(SelectionValue::Expression {
            boolean: Some(false),
            ..
        }) => None,
        Some(
            SelectionValue::Bare
            | SelectionValue::Text { .. }
            | SelectionValue::Expression {
                boolean: Some(true),
                ..
            },
        ) => Some(OptionArgument::One),
        Some(SelectionValue::Expression { value, .. }) => Some(copy(*value)),
        Some(SelectionValue::Empty) => unreachable!("an empty selected is skipped"),
    };
    lowering.request("ssrOption");
    let form = AttributeForm::Option {
        value,
        select: select.map(str::to_owned),
        own,
    };
    Some((
        Attribute {
            span,
            form,
            link: None,
        },
        dynamic,
    ))
}

/// Whether the attribute is one a link claim reads.
pub(crate) fn is_link_attribute(key: &str) -> bool {
    matches!(
        key,
        "href" | "target" | "rel" | "download" | "link" | "aria-current"
    )
}

/// A link-claim anchor's hole, after its attributes (Babel's `linkEntries`): `_$ssrLinkClaim`
/// of the hoisted object of its static link attributes, or of an object reading each dynamic
/// one's temp, behind a groupable thunk when one of those reads something reactive.
pub(crate) fn link_claim(
    lowering: &mut Lowering<'_, '_, '_, '_, '_>,
    span: Span,
    entries: Vec<(String, LinkEntry, bool)>,
    parts: &mut Parts,
) {
    lowering.request("ssrLinkClaim");
    let dynamic = entries.iter().any(|(_, _, dynamic)| *dynamic);
    let statics: Option<Vec<(String, String)>> = entries
        .iter()
        .map(|(key, entry, _)| match entry {
            LinkEntry::Static(text) => Some((key.clone(), text.clone())),
            LinkEntry::Temp(_) => None,
        })
        .collect();
    let hoisted = statics.map(|statics| lowering.link_object(statics));
    let attribute = Attribute {
        span,
        form: AttributeForm::LinkClaim {
            hoisted,
            entries: entries
                .into_iter()
                .map(|(key, entry, _)| (key, entry))
                .collect(),
        },
        link: None,
    };
    if dynamic {
        lowering.hoist(parts, span, Init::Attribute(attribute), true, false);
    } else {
        lowering.inline_attribute(parts, attribute);
    }
}

/// Writes one planned attribute: a static one into the markup; `prop:` and event handlers are
/// dropped, their values never evaluated; a ref is evaluated into a temp; any other value is a
/// hole, behind a thunk in a temp when it reads something reactive (tags count).
pub(crate) fn append<'p>(
    lowering: &mut Lowering<'_, '_, '_, '_, 'p>,
    tag: &str,
    attribute: &Planned<'p>,
    parts: &mut Parts,
    mut links: Option<&mut Vec<(String, LinkEntry, bool)>>,
    content: &mut Content<'p>,
) -> Result<(), Refusal> {
    let key = attribute.key.as_str();
    // A candidate anchor's link attribute is recorded for its hole: a static one as the string
    // it carries, a dynamic one as the temp its hole assigns.
    let link = links.is_some() && is_link_attribute(key);
    let mut record = |text: String| {
        if link && let Some(links) = links.as_deref_mut() {
            links.push((key.to_owned(), LinkEntry::Static(text), false));
        }
    };
    let reserved = key
        .split_once(':')
        .is_some_and(|(prefix, _)| prefix == "prop");
    let child = solid_html::is_child_property(key);
    match &attribute.value {
        Value::Bare if reserved || child || key == "$ServerOnly" => {}
        Value::Bare => {
            record(String::new());
            push_bare(parts, key);
        }
        // A `prop:` value or a child property takes the runtime branch even when static.
        Value::Text(_) | Value::Folded(_) if reserved => {}
        Value::Text(text) if child => content.record(tag, key, ChildPropertyValue::Text(text)),
        Value::Folded(folded) if child => {
            content.record(tag, key, ChildPropertyValue::Folded(folded));
        }
        Value::Text(_) | Value::Folded(_) if key == "$ServerOnly" => {}
        Value::Text(text) => {
            record((*text).to_owned());
            push_static(
                parts,
                key,
                &solid_html::normalize_attribute_value(key, text),
            );
        }
        Value::Folded(Confident::Bool(true)) => {
            record(String::new());
            push_bare(parts, key);
        }
        Value::Folded(Confident::Bool(false)) => {}
        Value::Folded(Confident::Str(text)) => {
            record(text.clone());
            push_static(
                parts,
                key,
                &solid_html::normalize_attribute_value(key, text),
            );
        }
        Value::Folded(Confident::Num(number)) => {
            let text = format_number(*number);
            record(text.clone());
            push_static(parts, key, &text);
        }
        Value::Runtime(AttrSlot::Event { .. }) => {}
        Value::Runtime(AttrSlot::Ref(shape)) => {
            let PlanExpr::Source(value) = &shape.value else {
                unreachable!("a ref is written");
            };
            lowering.keep_source(value.0);
            let name = lowering.names.fresh("_ref$");
            lowering.declare(name, Init::Ref(*value));
        }
        Value::Runtime(AttrSlot::Write { .. }) if reserved => {}
        Value::Runtime(AttrSlot::Write {
            child: planned,
            nullish,
            object,
            ..
        }) if child => {
            let insert = planned
                .as_deref()
                .expect("a child property is planned as a child");
            content.record(
                tag,
                key,
                ChildPropertyValue::Hole(insert, *nullish, object.as_deref()),
            );
        }
        // An object is written as it is (legacy's server transform folded its values in place).
        Value::Runtime(AttrSlot::Children(children)) => {
            let insert = children
                .child
                .as_ref()
                .expect("planned as a child when not folded");
            content.record(tag, key, ChildPropertyValue::Hole(insert, false, None));
        }
        Value::Runtime(AttrSlot::Write {
            value,
            span,
            dynamic_with_tags,
            marked,
            object,
            template,
            ..
        }) => {
            let PlanExpr::Source(value) = value else {
                unreachable!("an attribute value is written");
            };
            lowering.keep_source(value.0);
            let dynamic = *dynamic_with_tags && !marked;
            // A link attribute's value is evaluated once into a temp the link hole reads.
            let link = match links {
                Some(links) if link => {
                    let temp = lowering.names.fresh("_lv$");
                    lowering.bare_temp(&temp);
                    links.push((key.to_owned(), LinkEntry::Temp(temp.clone()), dynamic));
                    Some(temp)
                }
                Some(_) | None => None,
            };
            write(
                lowering,
                tag,
                key,
                *span,
                *value,
                object.as_deref(),
                *template,
                dynamic,
                link,
                parts,
            )?;
        }
        Value::Runtime(AttrSlot::Inline { .. }) => unreachable!("planned as a value"),
    }
    Ok(())
}

/// An attribute value written at runtime (Babel's SSR dynamic branch).
#[allow(clippy::too_many_arguments)]
fn write<'p>(
    lowering: &mut Lowering<'_, '_, '_, '_, 'p>,
    tag: &str,
    key: &str,
    span: Span,
    value: solid_plan::ExprRef,
    object: Option<&'p solid_plan::ObjectValue>,
    template: bool,
    dynamic: bool,
    link: Option<String>,
    parts: &mut Parts,
) -> Result<(), Refusal> {
    let spread = object.is_some_and(|object| {
        object
            .properties
            .iter()
            .any(|property| property.key == ObjectKey::Spread)
    });
    if let Some(object) = object
        && !spread
        && object
            .properties
            .iter()
            .any(|property| matches!(property.key, ObjectKey::Unnamed { .. }))
        && matches!(key, "class" | "style")
    {
        return Err(Unsupported::new(span, "SSR object key without text").into());
    }
    let form = match (key, object) {
        // A nullish `class` or `style` omits the attribute.
        ("class" | "style", None) => {
            let class = key == "class";
            let parameter = lowering.names.fresh("_v$");
            lowering.request("ssrAttribute");
            lowering.request(if class { "ssrClassName" } else { "ssrStyle" });
            AttributeForm::Nullable {
                class,
                parameter,
                value,
            }
        }
        ("style", Some(object)) if spread => {
            lowering.request("ssrStyle");
            AttributeForm::StyleSpread { value, object }
        }
        // An empty style writes nothing.
        ("style", Some(object)) if object.properties.is_empty() => return Ok(()),
        ("style", Some(object)) => {
            lowering.request(if object.properties.len() == 1 {
                "ssrStyleProperty"
            } else {
                "ssrStyleProperties"
            });
            AttributeForm::StyleObject { value, object }
        }
        ("class", Some(object)) if spread => {
            lowering.request("ssrClassName");
            AttributeForm::ClassSpread { value, object }
        }
        ("class", Some(object)) => AttributeForm::ClassObject { value, object },
        _ if template => AttributeForm::Quoted(value),
        _ => {
            lowering.request("ssrAttribute");
            AttributeForm::Escaped {
                name: key.to_owned(),
                value,
                object,
            }
        }
    };
    let quoted = form.quoted();
    if quoted {
        parts.push_str(" ");
        parts.push_str(key);
        parts.push_str("=\"");
    }
    let attribute = Attribute { span, form, link };
    if dynamic {
        // A stateful property is assigned after the other temps, and never grouped.
        let post = !quoted
            && !matches!(attribute.form, AttributeForm::Nullable { .. })
            && solid_html::dom_with_state(tag, key) == Some(solid_html::State::Stateful);
        lowering.hoist(parts, span, Init::Attribute(attribute), !post, post);
    } else {
        lowering.inline_attribute(parts, attribute);
    }
    if quoted {
        parts.push_str("\"");
    }
    Ok(())
}

fn push_bare(parts: &mut Parts, key: &str) {
    parts.push_str(" ");
    parts.push_str(key);
}

/// ` key="value"`, or ` key` for an empty value.
fn push_static(parts: &mut Parts, key: &str, value: &str) {
    if value.is_empty() {
        return push_bare(parts, key);
    }
    parts.push_str(" ");
    parts.push_str(key);
    parts.push_str("=\"");
    parts.push_str(&solid_html::escape_attribute(value));
    parts.push_str("\"");
}

/// What a link attribute's value is at compile time.
enum LinkStatic<'v> {
    Bare,
    Text(std::borrow::Cow<'v, str>),
    Omitted,
}

fn link_static<'v>(value: &Value<'v>) -> Option<LinkStatic<'v>> {
    match value {
        Value::Bare | Value::Folded(Confident::Bool(true)) => Some(LinkStatic::Bare),
        Value::Folded(Confident::Bool(false)) => Some(LinkStatic::Omitted),
        Value::Text(text) => Some(LinkStatic::Text((*text).into())),
        Value::Folded(Confident::Str(text)) => Some(LinkStatic::Text(text.as_str().into())),
        Value::Folded(Confident::Num(number)) => {
            Some(LinkStatic::Text(format_number(*number).into()))
        }
        Value::Runtime(_) => None,
    }
}

/// Whether an anchor gets the `ssrLinkClaim` hole (Babel's `isLinkClaimCandidate`): it has an
/// `href`, and nothing the compiler can see rules it out as the current page (a static
/// non-empty `target`, a `download`, a `rel` naming `external`, an author's `aria-current`, an
/// empty `href` or one with a scheme other than HTTP's).
fn is_link_claim_candidate(attributes: &[Planned<'_>]) -> bool {
    let mut href = false;
    for attribute in attributes {
        let key = attribute.key.as_str();
        if !matches!(
            key,
            "href" | "target" | "rel" | "download" | "link" | "aria-current"
        ) {
            continue;
        }
        let value = link_static(&attribute.value);
        if key == "href" {
            match value {
                Some(LinkStatic::Omitted) => continue,
                None => href = true,
                Some(LinkStatic::Bare) => return false,
                Some(LinkStatic::Text(text)) => {
                    href = true;
                    if text.is_empty() {
                        return false;
                    }
                    if let Some(scheme) = href_scheme(&text)
                        && !scheme.eq_ignore_ascii_case("http")
                        && !scheme.eq_ignore_ascii_case("https")
                    {
                        return false;
                    }
                }
            }
            continue;
        }
        match (key, value) {
            (_, None | Some(LinkStatic::Omitted)) | ("link", _) => {}
            ("target", Some(LinkStatic::Text(text))) if !text.is_empty() => return false,
            ("rel", Some(LinkStatic::Text(text)))
                if text.split_whitespace().any(|token| token == "external") =>
            {
                return false;
            }
            ("download" | "aria-current", Some(_)) => return false,
            _ => {}
        }
    }
    href
}

/// The URL scheme at the start of an href (`^[a-zA-Z][a-zA-Z0-9+.-]*:`), without the colon.
fn href_scheme(href: &str) -> Option<&str> {
    let bytes = href.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    let end = bytes
        .iter()
        .position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-')))?;
    (bytes[end] == b':').then(|| &href[..end])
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
        AttrSlot::Children(children) => match &children.child {
            Some(child) => &child.value,
            None => return,
        },
    };
    if let PlanExpr::Source(value) = value {
        found(value.0);
    }
}
