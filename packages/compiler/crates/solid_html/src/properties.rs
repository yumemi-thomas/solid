//! Stateful DOM properties (`input.value`, `video.muted`, ...), and the two normalizations every
//! output mode applies to an element's attributes before writing them: Babel's
//! `transformSpecialCaseAttributes` and the dedupe that follows it.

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
pub fn stateful_beside_default(tag: &str, name: &str, has: impl Fn(&str) -> bool) -> bool {
    if dom_with_state(tag, name) != Some(State::Stateful) {
        return false;
    }
    let default = format!("default{}{}", name[..1].to_uppercase(), &name[1..]);
    dom_with_state(tag, &default).is_some() && has(&default)
}

/// What the special case reads of an attribute's value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Literal {
    /// Known at compile time: written without a value, a string, or a literal (once folded).
    pub literal: bool,
    /// The value is `null`.
    pub null: bool,
}

/// An attribute in an output mode's planning, as the normalizations read and rename it.
pub trait NamedAttribute {
    fn key(&self) -> &str;
    fn set_key(&mut self, key: String);
    fn literal(&self) -> Literal;
}

/// Babel's `transformSpecialCaseAttributes`: a stateful property's default (the `default` form,
/// or the property itself when its `default` form is absent) is renamed to its attribute when it
/// is a literal, or on the `server`, whose markup has no state to keep, whatever it is; anything
/// else becomes a `prop:` write. Returns the index of a textarea's default value, which is
/// content rather than an attribute (a literal one, or any but `null` on the server), still in
/// the list for the caller to move.
pub fn special_case_properties<A: NamedAttribute>(
    tag: &str,
    attributes: &mut [A],
    server: bool,
) -> Option<usize> {
    let is = |name: &str| tag.eq_ignore_ascii_case(name);
    let textarea = is("textarea");
    let properties: &[&str] = if is("input") {
        &["value", "defaultValue", "checked", "defaultChecked"]
    } else if is("select") {
        &["value"]
    } else if is("option") {
        &["value", "selected", "defaultSelected"]
    } else if textarea {
        &["value", "defaultValue"]
    } else if is("video") || is("audio") {
        &["muted", "defaultMuted"]
    } else {
        return None;
    };
    let present: Vec<(&str, usize)> = properties
        .iter()
        .filter_map(|property| {
            attributes
                .iter()
                .position(|attribute| attribute.key() == *property)
                .map(|index| (*property, index))
        })
        .collect();
    let mut content = None;
    for &(property, index) in &present {
        let Literal { literal, null } = attributes[index].literal();
        let default_key = format!("default{}{}", property[..1].to_uppercase(), &property[1..]);
        let is_default =
            property.contains("default") || !present.iter().any(|(other, _)| *other == default_key);
        let attribute = property.replace("default", "").to_lowercase();
        if is_default && textarea && attribute == "value" && !null && (server || literal) {
            content = Some(index);
        } else if is_default && (literal || server) {
            if property != attribute {
                attributes[index].set_key(attribute);
            }
        } else {
            attributes[index].set_key(format!("prop:{property}"));
        }
    }
    content
}

/// The last attribute of a name wins (`ref` may repeat).
pub fn dedupe<A: NamedAttribute>(attributes: &mut Vec<A>) {
    let mut seen: Vec<String> = Vec::new();
    let mut kept = Vec::with_capacity(attributes.len());
    for attribute in attributes.drain(..).rev() {
        if attribute.key() == "ref" || !seen.iter().any(|key| key == attribute.key()) {
            seen.push(attribute.key().to_owned());
            kept.push(attribute);
        }
    }
    kept.reverse();
    *attributes = kept;
}
