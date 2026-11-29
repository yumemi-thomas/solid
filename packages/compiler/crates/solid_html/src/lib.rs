//! HTML knowledge shared by the output modes that write markup as strings (the DOM's cloned
//! templates, the server's rendered strings) and by the plan: which elements are void or
//! namespaced, which DOM properties hold state, how text and attribute values are escaped, and
//! whether a browser would parse a template as written.
//!
//! Nothing here reads the syntax tree: each function takes the names and values it decides on.

mod properties;
pub mod validate;

pub use properties::{
    Literal, NamedAttribute, State, dedupe, dom_with_state, special_case_properties,
    stateful_beside_default,
};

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

/// Properties that hold an element's content: never template attributes.
pub fn is_child_property(name: &str) -> bool {
    matches!(name, "innerHTML" | "textContent" | "innerText" | "children")
}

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

pub fn is_svg_element(name: &str) -> bool {
    SVG_ELEMENTS.contains(&name)
}

pub fn is_mathml_element(name: &str) -> bool {
    MATHML_ELEMENTS.contains(&name)
}

/// The element a template rooted at `tag` is parsed inside (`svg` or `math`): an SVG or MathML
/// element other than the namespace roots themselves, by its name or its `xmlns` attribute.
pub fn xml_wrapper(tag: &str, xmlns: Option<&str>) -> Option<&'static str> {
    if tag == "svg" || tag == "math" {
        return None;
    }
    if is_svg_element(tag) || xmlns == Some("http://www.w3.org/2000/svg") {
        return Some("svg");
    }
    if is_mathml_element(tag) || xmlns == Some("http://www.w3.org/1998/Math/MathML") {
        return Some("math");
    }
    None
}

/// A folded value is plain text: `&` and `<` are escaped.
pub fn escape_text_value(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;")
}

/// Attribute values escape `&`, `"` and `<`.
pub fn escape_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// `class` and `style` values collapse whitespace, and styles drop the space after `;` and `:`.
pub fn normalize_attribute_value(name: &str, value: &str) -> String {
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
