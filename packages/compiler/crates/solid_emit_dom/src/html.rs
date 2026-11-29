//! HTML knowledge only the DOM templates need: which closing tags the parser implies, and how
//! attributes are written when quotes and spacing are omitted. What other modes share is in
//! `solid_html`.

pub(crate) use solid_html::{
    escape_attribute, escape_text_value, is_child_property, is_void_element,
    normalize_attribute_value,
};

/// Elements whose closing tag a nested context always keeps.
pub(crate) const ALWAYS_CLOSE_ELEMENTS: &[&str] = &[
    "title", "style", "a", "strong", "small", "b", "u", "i", "em", "s", "code", "object", "table",
    "button", "textarea", "select", "iframe", "script", "noscript", "template", "fieldset", "form",
    "marquee", "applet", "xmp", "noembed", "noframes", "big", "font", "nobr", "strike", "tt",
    "svg", "math",
];

const INTEGRATION_POINTS: &[&str] = &[
    "foreignobject",
    "desc",
    "title",
    "mi",
    "mo",
    "mn",
    "ms",
    "mtext",
    "annotation-xml",
];

pub(crate) fn is_integration_point(name: &str) -> bool {
    INTEGRATION_POINTS
        .iter()
        .any(|point| point.eq_ignore_ascii_case(name))
}

pub(crate) const BLOCK_ELEMENTS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "li",
    "listing",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "search",
    "section",
    "summary",
    "table",
    "ul",
];

/// JSX text keeps its entities: only `<` is escaped.
pub(crate) fn escape_text(value: &str) -> String {
    value.replace('<', "&lt;")
}

/// The separator before an attribute: none after a quoted value when attribute spacing is
/// omitted.
fn attribute_prefix(template: &str, omit_attribute_spacing: bool) -> &'static str {
    if omit_attribute_spacing && template.ends_with('"') {
        ""
    } else {
        " "
    }
}

pub(crate) fn append_bare_attribute(template: &mut String, name: &str, omit_spacing: bool) {
    template.push_str(attribute_prefix(template, omit_spacing));
    template.push_str(name);
}

pub(crate) fn append_attribute(
    template: &mut String,
    name: &str,
    value: &str,
    omit_quotes: bool,
    omit_spacing: bool,
) {
    let value = normalize_attribute_value(name, value);
    // An empty value (after normalization) is written bare.
    if value.is_empty() {
        append_bare_attribute(template, name, omit_spacing);
        return;
    }
    template.push_str(attribute_prefix(template, omit_spacing));
    template.push_str(name);
    template.push('=');
    // Whether quotes are needed is decided on the unescaped text.
    let escaped = escape_attribute(&value);
    if omit_quotes && can_omit_quotes(&value) {
        template.push_str(&escaped);
    } else {
        template.push('"');
        template.push_str(&escaped);
        template.push('"');
    }
}

fn can_omit_quotes(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|character| {
            !matches!(
                character,
                ' ' | '\t' | '\n' | '\r' | '"' | '\'' | '`' | '=' | '<' | '>'
            )
        })
}
