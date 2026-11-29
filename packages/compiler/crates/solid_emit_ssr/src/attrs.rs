//! Attributes: SSR's attribute planning (Babel's shared preprocessing with `willBeSSR`), and
//! what each planned attribute writes into the template (`transformAttributes`).

use oxc_span::Span;
use solid_plan::{AttrSlot, Confident, Element, InlineValue, ObjectKey, PlanExpr, Unsupported};
use solid_semantic::static_value::format_number;

use crate::lower::Lowering;
use crate::template::Parts;
use crate::{Attribute, AttributeForm, Init, Refusal};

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
            Value::Runtime(AttrSlot::Event { .. } | AttrSlot::Ref(_) | AttrSlot::Inline { .. }) => {
                (false, false)
            }
        };
        solid_html::Literal { literal, null }
    }
}

/// The SSR attribute planning: `$key` becomes `_key` (server markup identity), the stateful
/// properties' special case renames every default to its attribute (a textarea's default is
/// its content), then the last attribute of a name wins. No style or class splitting.
pub(crate) fn plan(element: &Element) -> Result<Vec<Planned<'_>>, Refusal> {
    let mut attributes = Vec::with_capacity(element.attrs.len());
    for slot in &element.attrs {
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
        };
        let key = if key == "$key" { "_key" } else { key };
        attributes.push(Planned {
            key: key.to_owned(),
            value,
            span,
        });
    }
    if solid_html::special_case_properties(&element.tag, &mut attributes, true).is_some() {
        return Err(Unsupported::new(element.span, "SSR textarea value").into());
    }
    solid_html::dedupe(&mut attributes);
    if element.tag == "a" && is_link_claim_candidate(&attributes) {
        return Err(Unsupported::new(element.span, "SSR link claim").into());
    }
    Ok(attributes)
}

/// Writes one planned attribute: a static one into the markup; `prop:` and event handlers are
/// dropped, their values never evaluated; a ref is evaluated into a temp; any other value is a
/// hole, behind a thunk in a temp when it reads something reactive (tags count).
pub(crate) fn append<'p>(
    lowering: &mut Lowering<'_, '_, '_, '_, 'p>,
    tag: &str,
    attribute: &Planned<'p>,
    parts: &mut Parts,
) -> Result<(), Refusal> {
    let key = attribute.key.as_str();
    let reserved = key
        .split_once(':')
        .is_some_and(|(prefix, _)| prefix == "prop");
    let child = solid_html::is_child_property(key);
    match &attribute.value {
        Value::Bare if reserved || child || key == "$ServerOnly" => {}
        Value::Bare => push_bare(parts, key),
        // A `prop:` value or a child property takes the runtime branch even when static.
        Value::Text(_) | Value::Folded(_) if reserved => {}
        Value::Text(_) | Value::Folded(_) if child => {
            return Err(Unsupported::new(attribute.span, "SSR child property").into());
        }
        Value::Text(_) | Value::Folded(_) if key == "$ServerOnly" => {}
        Value::Text(text) => push_static(
            parts,
            key,
            &solid_html::normalize_attribute_value(key, text),
        ),
        Value::Folded(Confident::Bool(true)) => push_bare(parts, key),
        Value::Folded(Confident::Bool(false)) => {}
        Value::Folded(Confident::Str(text)) => {
            push_static(
                parts,
                key,
                &solid_html::normalize_attribute_value(key, text),
            );
        }
        Value::Folded(Confident::Num(number)) => push_static(parts, key, &format_number(*number)),
        Value::Runtime(AttrSlot::Event { .. }) => {}
        Value::Runtime(AttrSlot::Ref(shape)) => {
            let PlanExpr::Source(value) = &shape.value else {
                unreachable!("a ref is written");
            };
            let name = lowering.names.fresh("_ref$");
            lowering.declare(name, Init::Ref(*value));
        }
        Value::Runtime(AttrSlot::Write { .. }) if reserved => {}
        Value::Runtime(AttrSlot::Write { span, .. }) if child => {
            return Err(Unsupported::new(*span, "SSR child property").into());
        }
        Value::Runtime(AttrSlot::Write {
            value,
            span,
            dynamic_with_tags,
            marked,
            object,
            template,
            function_body,
            ..
        }) => {
            let PlanExpr::Source(value) = value else {
                unreachable!("an attribute value is written");
            };
            let dynamic = *dynamic_with_tags && !marked;
            lowering.inline_function |= *function_body && !dynamic;
            write(
                lowering,
                tag,
                key,
                *span,
                *value,
                object.as_deref(),
                *template,
                dynamic,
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
    let attribute = Attribute { span, form };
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
