//! Which `<script>`/`<style>` elements sit in SVG or MathML (foreign) content.
//!
//! In HTML those two are raw text, so markup written as strings carries their children as they
//! are. Under `<svg>`/`<math>` they are ordinary elements whose text parses as markup and
//! character references, so it escapes like any other text. Babel's `isInForeignContent`: the
//! nearest JSX ancestor that settles the namespace decides, components are transparent, and an
//! element with no deciding ancestor is HTML. Ancestors count through expressions (a hole's
//! JSX, a callback's), so this is one walk over the untouched module, not a property of one
//! root; the plan makes it only for a module whose roots hold one of those tags.

use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_syntax::node::NodeId;
use rustc_hash::FxHashSet;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// Start tags that leave foreign content as HTML elements (`font` only with color, face or
/// size, so it is left undecided).
const BREAKOUT_TAGS: &[&str] = &[
    "b",
    "big",
    "blockquote",
    "body",
    "br",
    "center",
    "code",
    "dd",
    "div",
    "dl",
    "dt",
    "em",
    "embed",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "hr",
    "i",
    "img",
    "li",
    "listing",
    "menu",
    "meta",
    "nobr",
    "ol",
    "p",
    "pre",
    "ruby",
    "s",
    "small",
    "span",
    "strike",
    "strong",
    "sub",
    "sup",
    "table",
    "tt",
    "u",
    "ul",
    "var",
];

/// SVG's HTML integration points and MathML's text integration points.
const HTML_INTEGRATION_POINTS: &[&str] = &[
    "foreignObject",
    "desc",
    "title",
    "mi",
    "mo",
    "mn",
    "ms",
    "mtext",
];

#[derive(Clone, Copy, PartialEq)]
enum Namespace {
    Html,
    Foreign,
    Undecided,
}

/// The `<script>`/`<style>` elements of `program` in foreign content.
pub(crate) fn raw_text_in_foreign_content(program: &Program<'_>) -> FxHashSet<NodeId> {
    let mut collector = Collector {
        ancestors: Vec::new(),
        found: FxHashSet::default(),
    };
    collector.visit_program(program);
    collector.found
}

struct Collector {
    ancestors: Vec<Namespace>,
    found: FxHashSet<NodeId>,
}

impl<'a> Visit<'a> for Collector {
    fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
        let Some(tag) = native_tag(&element.opening_element.name) else {
            // Components are transparent: their children usually render in place.
            return walk::walk_jsx_element(self, element);
        };
        if (tag == "script" || tag == "style")
            && (has_foreign_xmlns(element)
                || self
                    .ancestors
                    .iter()
                    .rev()
                    .find(|namespace| **namespace != Namespace::Undecided)
                    == Some(&Namespace::Foreign))
        {
            self.found.insert(element.node_id());
        }
        self.ancestors.push(classify(element, &tag));
        walk::walk_jsx_element(self, element);
        self.ancestors.pop();
    }
}

/// A native element's tag as written (`ns:name` for a namespaced one); `None` for a component.
fn native_tag(name: &JSXElementName<'_>) -> Option<String> {
    match name {
        JSXElementName::Identifier(identifier) => Some(identifier.name.to_string()),
        JSXElementName::IdentifierReference(identifier) => {
            let first = identifier.name.chars().next()?;
            (!(first.is_ascii_uppercase() || first == '_' || first == '$'))
                .then(|| identifier.name.to_string())
        }
        JSXElementName::NamespacedName(name) => {
            Some(format!("{}:{}", name.namespace.name, name.name.name))
        }
        JSXElementName::MemberExpression(_) | JSXElementName::ThisExpression(_) => None,
    }
}

/// The first `name` attribute's string value (a string, or a string literal in a container).
fn static_attribute<'a>(element: &JSXElement<'a>, name: &str) -> Option<&'a str> {
    element.opening_element.attributes.iter().find_map(|item| {
        let JSXAttributeItem::Attribute(attribute) = item else {
            return None;
        };
        let JSXAttributeName::Identifier(identifier) = &attribute.name else {
            return None;
        };
        if identifier.name != name {
            return None;
        }
        match &attribute.value {
            Some(JSXAttributeValue::StringLiteral(literal)) => literal.value.as_str(),
            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                match &container.expression {
                    JSXExpression::StringLiteral(literal) => literal.value.as_str(),
                    _ => None,
                }
            }
            _ => None,
        }
    })
}

fn has_foreign_xmlns(element: &JSXElement<'_>) -> bool {
    matches!(static_attribute(element, "xmlns"), Some(SVG_NS | MATHML_NS))
}

fn classify(element: &JSXElement<'_>, tag: &str) -> Namespace {
    if HTML_INTEGRATION_POINTS.contains(&tag) || BREAKOUT_TAGS.contains(&tag) {
        return Namespace::Html;
    }
    if tag == "annotation-xml" {
        let encoding = static_attribute(element, "encoding").map(str::to_ascii_lowercase);
        return match encoding.as_deref() {
            Some("text/html" | "application/xhtml+xml") => Namespace::Html,
            _ => Namespace::Foreign,
        };
    }
    if has_foreign_xmlns(element)
        || (tag != "font"
            && (solid_html::is_svg_element(tag) || solid_html::is_mathml_element(tag)))
    {
        return Namespace::Foreign;
    }
    Namespace::Undecided
}
