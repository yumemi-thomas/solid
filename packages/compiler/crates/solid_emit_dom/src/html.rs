//! HTML knowledge the DOM templates need: void and namespaced elements, which closing tags the
//! parser implies, and escaping.

pub(crate) fn is_void_element(tag: &str) -> bool {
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

/// Properties that hold an element's content: never template attributes.
pub(crate) fn is_child_property(name: &str) -> bool {
    matches!(name, "innerHTML" | "textContent" | "innerText" | "children")
}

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

/// SVG element names, as the runtime's `SVGElements` set (`a`, `script`, `style` and `title`
/// left out as ambiguous with HTML).
const SVG_ELEMENTS: &[&str] = &[
    "altGlyph",
    "altGlyphDef",
    "altGlyphItem",
    "animate",
    "animateColor",
    "animateMotion",
    "animateTransform",
    "circle",
    "clipPath",
    "color-profile",
    "cursor",
    "defs",
    "desc",
    "ellipse",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "filter",
    "font",
    "font-face",
    "font-face-format",
    "font-face-name",
    "font-face-src",
    "font-face-uri",
    "foreignObject",
    "g",
    "glyph",
    "glyphRef",
    "hkern",
    "image",
    "line",
    "linearGradient",
    "marker",
    "mask",
    "metadata",
    "missing-glyph",
    "mpath",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "set",
    "stop",
    "svg",
    "switch",
    "symbol",
    "text",
    "textPath",
    "tref",
    "tspan",
    "use",
    "view",
    "vkern",
];

const MATHML_ELEMENTS: &[&str] = &[
    "annotation",
    "annotation-xml",
    "maction",
    "math",
    "menclose",
    "merror",
    "mfenced",
    "mfrac",
    "mi",
    "mmultiscripts",
    "mn",
    "mo",
    "mover",
    "mpadded",
    "mphantom",
    "mprescripts",
    "mroot",
    "mrow",
    "ms",
    "mspace",
    "msqrt",
    "mstyle",
    "msub",
    "msubsup",
    "msup",
    "mtable",
    "mtd",
    "mtext",
    "mtr",
    "munder",
    "munderover",
    "semantics",
];

pub(crate) fn is_svg_element(name: &str) -> bool {
    SVG_ELEMENTS.contains(&name)
}

pub(crate) fn is_mathml_element(name: &str) -> bool {
    MATHML_ELEMENTS.contains(&name)
}

/// JSX text keeps its entities: only `<` is escaped.
pub(crate) fn escape_text(value: &str) -> String {
    value.replace('<', "&lt;")
}

/// A folded value is plain text: `&` and `<` are escaped.
pub(crate) fn escape_text_value(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;")
}

/// Attribute values escape `&`, `"` and `<`.
fn escape_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// `class` and `style` values collapse whitespace, and styles drop the space after `;` and `:`.
pub(crate) fn normalize_attribute_value(name: &str, value: &str) -> String {
    if name != "style" && name != "class" {
        return value.to_owned();
    }
    let mut normalized = String::new();
    let mut previous_was_whitespace = false;
    for character in value.chars().filter(|c| *c != '\r') {
        if character.is_whitespace() {
            if !previous_was_whitespace {
                normalized.push(' ');
                previous_was_whitespace = true;
            }
        } else {
            normalized.push(character);
            previous_was_whitespace = false;
        }
    }
    if name == "style" {
        normalized.replace("; ", ";").replace(": ", ":")
    } else {
        normalized
    }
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
