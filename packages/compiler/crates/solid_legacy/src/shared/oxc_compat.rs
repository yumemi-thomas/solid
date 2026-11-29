//! Readers that keep the compiler on the string and property-name semantics
//! it had before Oxc 0.160.
//!
//! Oxc 0.160 stores string values as `JSStr` (WTF-8, lone surrogates kept as
//! such) and dropped the `computed` flag from property keys in favor of
//! separate `Static*` key variants.

use std::{borrow::Cow, fmt::Write};

use oxc_ast::ast::PropertyKey;
use oxc_str::JSStr;

/// A JavaScript string value as text, in the encoding Oxc used before 0.160:
/// valid UTF-8 is returned as is; a value with a lone surrogate encodes it as
/// `\u{FFFD}` followed by its four lowercase hex digits, and escapes a literal
/// `\u{FFFD}` as `\u{FFFD}fffd`.
pub(crate) fn legacy_str(value: JSStr<'_>) -> Cow<'_, str> {
    if let Some(text) = value.as_str() {
        return Cow::Borrowed(text);
    }
    let mut text = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch.to_char() {
            Some('\u{FFFD}') => text.push_str("\u{FFFD}fffd"),
            Some(ch) => text.push(ch),
            None => write!(text, "\u{FFFD}{:04x}", ch.to_u32()).unwrap(),
        }
    }
    Cow::Owned(text)
}

/// `PropertyKey::static_name` as Oxc 0.144 defined it: numbers use Rust's
/// `f64` formatting, and computed and non-computed literal keys alike have a
/// name. Only the node-gated passes (directives, refresh) read it.
#[cfg_attr(not(feature = "node"), allow(dead_code))]
pub(crate) fn static_name<'a>(key: &PropertyKey<'a>) -> Option<Cow<'a, str>> {
    match key {
        PropertyKey::StaticIdentifier(ident) => Some(Cow::Borrowed(ident.name.as_str())),
        PropertyKey::StringLiteral(lit) | PropertyKey::StaticStringLiteral(lit) => {
            Some(legacy_str(lit.value))
        }
        PropertyKey::RegExpLiteral(lit) => Some(Cow::Owned(lit.regex.to_string())),
        PropertyKey::NumericLiteral(lit) | PropertyKey::StaticNumericLiteral(lit) => {
            Some(Cow::Owned(lit.value.to_string()))
        }
        PropertyKey::BigIntLiteral(lit) | PropertyKey::StaticBigIntLiteral(lit) => {
            Some(Cow::Borrowed(lit.value.as_str()))
        }
        PropertyKey::NullLiteral(_) => Some(Cow::Borrowed("null")),
        PropertyKey::TemplateLiteral(lit) => lit.single_quasi().map(legacy_str),
        _ => None,
    }
}
