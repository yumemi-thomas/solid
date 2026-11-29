//! DOM property facts the plan and the DOM emitter share.

/// Stateful DOM properties and their locked `default` forms.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Stateful,
    Locked,
}

pub fn dom_with_state(tag: &str, name: &str) -> Option<State> {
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

/// Whether `name` is a stateful property of `tag` written beside its `default` form, which
/// the transform then writes at runtime.
pub(crate) fn stateful_beside_default(tag: &str, name: &str, has: impl Fn(&str) -> bool) -> bool {
    if dom_with_state(tag, name) != Some(State::Stateful) {
        return false;
    }
    let default = format!("default{}{}", name[..1].to_uppercase(), &name[1..]);
    dom_with_state(tag, &default).is_some() && has(&default)
}
