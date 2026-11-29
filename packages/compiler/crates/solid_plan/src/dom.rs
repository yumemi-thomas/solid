//! DOM property facts the plan and the DOM emitter share.

/// Stateful DOM properties and their locked `default` forms.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Stateful,
    Locked,
}

pub fn dom_with_state(tag: &str, name: &str) -> Option<State> {
    // Only these names are stateful anywhere; most attributes stop here.
    if !matches!(
        name,
        "value"
            | "checked"
            | "selected"
            | "muted"
            | "defaultValue"
            | "defaultChecked"
            | "defaultSelected"
            | "defaultMuted"
    ) || !(4..=8).contains(&tag.len())
    {
        return None;
    }
    let mut upper = [0u8; 8];
    upper[..tag.len()].copy_from_slice(tag.as_bytes());
    upper.make_ascii_uppercase();
    match &upper[..tag.len()] {
        b"INPUT" => match name {
            "value" | "checked" => Some(State::Stateful),
            "defaultValue" | "defaultChecked" => Some(State::Locked),
            _ => None,
        },
        b"SELECT" => (name == "value").then_some(State::Stateful),
        b"OPTION" => match name {
            "value" | "selected" => Some(State::Stateful),
            "defaultSelected" => Some(State::Locked),
            _ => None,
        },
        b"TEXTAREA" => match name {
            "value" => Some(State::Stateful),
            "defaultValue" => Some(State::Locked),
            _ => None,
        },
        b"VIDEO" | b"AUDIO" => match name {
            "muted" => Some(State::Stateful),
            "defaultMuted" => Some(State::Locked),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `name` is a stateful property of `tag` written beside its `default` form, which
/// the transform then writes at runtime.
pub(crate) fn stateful_beside_default(tag: &str, name: &str, has: impl Fn(&str) -> bool) -> bool {
    if dom_with_state(tag, name) != Some(State::Stateful) {
        return false;
    }
    let default = format!("default{}{}", name[..1].to_uppercase(), &name[1..]);
    dom_with_state(tag, &default).is_some() && has(&default)
}

/// An HTML element with no content or closing tag.
pub fn is_void_element(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}
