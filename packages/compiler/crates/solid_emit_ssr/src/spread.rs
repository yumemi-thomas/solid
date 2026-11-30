//! Lays out a native element with a spread (Babel's SSR `createElement`): its props sources in
//! source order, the static attributes after its last spread baked into markup, its children,
//! and the refs that run setup, in the order legacy allocates their names (the children's, then
//! the skip predicate's).

use solid_kernel::Diagnostic;
use solid_plan::{
    AttrSlot, Confident, Element, PlanExpr, PlanNode, Spread, SpreadEntry, SpreadValue, Unsupported,
};
use solid_semantic::static_value::format_number;

use crate::attrs::is_link_attribute;
use crate::lower::{Lowering, removed_attribute};
use crate::template::{ascii_attributes, raw_text_close};
use crate::{
    Init, Refusal, SourceForm, SpreadChild, SpreadLayout, SpreadProp, SpreadSource, TailPart,
};

impl<'p> Lowering<'_, '_, '_, '_, 'p> {
    /// `top_level`: lowered as a template of its own (a root, a component's or a fragment's
    /// child), which hydratable output tells `ssrElement`.
    pub(crate) fn spread_element(
        &mut self,
        element: &'p Element,
        top_level: bool,
    ) -> Result<SpreadLayout<'p>, Refusal> {
        if let Some(error) = removed_attribute(element, self.source) {
            return Err(Refusal::Error(error));
        }
        let spread = element.spread.as_ref().expect("a spread element");
        self.request("ssrElement");
        let (sources, keys, parts) = self.spread_props(element, spread);
        // HTML's `<script>` and `<style>` are raw text: their children are not escaped.
        let raw =
            matches!(element.tag.as_str(), "script" | "style") && !element.flags.foreign_raw_text;
        let children = self.spread_children(element, raw)?;
        let hydratable = self.emitter.options.hydratable;
        // A ref that calls something runs its setup where the client's would: after the spread
        // is applied, in the markup thunk.
        let refs = element
            .attrs
            .iter()
            .filter_map(|slot| match slot {
                AttrSlot::Ref(shape) if shape.calls => match shape.value {
                    PlanExpr::Source(value) => Some(value),
                    PlanExpr::Folded(_) | PlanExpr::Synth(_) | PlanExpr::Show(_) => {
                        unreachable!("a ref is written")
                    }
                },
                AttrSlot::Ref(_)
                | AttrSlot::Inline { .. }
                | AttrSlot::Write { .. }
                | AttrSlot::Children(_)
                | AttrSlot::Event { .. } => None,
            })
            .collect();
        let tail = (!keys.is_empty()).then(|| (self.skip(keys), parts));
        Ok(SpreadLayout {
            element,
            sources,
            children_thunk: !children.is_empty() && (hydratable || element.tag == "select"),
            children,
            hydrating: top_level && hydratable,
            tail,
            refs,
        })
    }

    /// The props sources: a lone spread as it is; otherwise each spread after an object of the
    /// attributes written since the one before, the attributes after the last spread that are
    /// markup baked (their keys, and the markup's parts), an empty object when nothing else
    /// remains. `ref`, `prop:` and event handlers render nothing; `children` beside JSX children
    /// neither.
    #[allow(clippy::type_complexity)]
    fn spread_props(
        &mut self,
        element: &'p Element,
        spread: &'p Spread,
    ) -> (Vec<SpreadSource<'p>>, Vec<String>, Vec<TailPart>) {
        let source = |value, dynamic: bool, plain_call: bool| SpreadSource::Value {
            value,
            form: match (dynamic, plain_call) {
                (false, _) => SourceForm::Raw,
                (true, true) => SourceForm::Callee,
                (true, false) => SourceForm::Thunk,
            },
        };
        if let [
            SpreadEntry::Source {
                value,
                dynamic,
                plain_call,
                ..
            },
        ] = spread.entries.as_slice()
        {
            return (
                vec![source(*value, *dynamic, *plain_call)],
                Vec::new(),
                Vec::new(),
            );
        }
        let tag = element.tag.as_str();
        let last = spread
            .entries
            .iter()
            .rposition(|entry| matches!(entry, SpreadEntry::Source { .. }))
            .unwrap_or(0);
        let mut sources = Vec::with_capacity(spread.entries.len());
        let mut running = Vec::new();
        let mut keys = Vec::new();
        let mut parts: Vec<TailPart> = Vec::new();
        for (index, entry) in spread.entries.iter().enumerate() {
            let (key, span, value) = match entry {
                SpreadEntry::Source {
                    value,
                    span,
                    dynamic,
                    plain_call,
                    ..
                } => {
                    if !running.is_empty() {
                        sources.push(SpreadSource::Object {
                            span: *span,
                            props: std::mem::take(&mut running),
                        });
                    }
                    sources.push(source(*value, *dynamic, *plain_call));
                    continue;
                }
                SpreadEntry::Prop {
                    name, span, value, ..
                } => {
                    if (name == "children" && element.flags.has_jsx_children)
                        || name == "ref"
                        || name.starts_with("prop:")
                        || is_event_name(name)
                    {
                        continue;
                    }
                    (name.as_str(), *span, value)
                }
                SpreadEntry::Key { span, value, .. } => ("_key", *span, value),
            };
            // An anchor's link attributes stay sources: `ssrElement` collects them for the
            // render's link handler.
            if index > last
                && !(tag == "a" && is_link_attribute(key))
                && let Some(part) = self.tail_attribute(tag, key, span, value)
            {
                keys.push(key.to_owned());
                match (part, parts.last_mut()) {
                    (TailPart::Text(text), Some(TailPart::Text(last))) => last.push_str(&text),
                    (part, _) => parts.push(part),
                }
                continue;
            }
            let getter = matches!(
                value,
                SpreadValue::Expression {
                    dynamic_with_tags: true,
                    ..
                }
            );
            running.push(SpreadProp {
                key,
                span,
                value,
                getter,
            });
        }
        if !running.is_empty() || sources.is_empty() {
            sources.push(SpreadSource::Object {
                span: element.span,
                props: running,
            });
        }
        (sources, keys, parts)
    }

    /// What an attribute after the last spread contributes to the markup (Babel's
    /// `tailAttribute`): a static one as the template path writes it, any other expression
    /// `_$ssrElementAttribute("key", value)`. `None` for content rather than markup (a child
    /// property, a textarea's value, `$ServerOnly`) and a JSX value, which stay sources.
    fn tail_attribute(
        &mut self,
        tag: &str,
        key: &str,
        span: oxc_span::Span,
        value: &'p SpreadValue,
    ) -> Option<TailPart> {
        if solid_html::is_child_property(key)
            || key == "$ServerOnly"
            || (tag == "textarea" && matches!(key, "value" | "defaultValue"))
        {
            return None;
        }
        let mut markup = String::new();
        let mut text = |text: &str| {
            let text = solid_html::normalize_attribute_value(key, text);
            markup.push(' ');
            markup.push_str(key);
            if !text.is_empty() {
                markup.push_str("=\"");
                markup.push_str(&solid_html::escape_attribute(&text));
                markup.push('"');
            }
        };
        match value {
            SpreadValue::Bare
            | SpreadValue::Expression {
                literal: Some(Confident::Bool(true)),
                ..
            } => text(""),
            SpreadValue::Text(value) => text(value),
            SpreadValue::Expression {
                literal: Some(Confident::Bool(false)),
                ..
            } => {}
            SpreadValue::Expression {
                literal: Some(Confident::Str(value)),
                ..
            } => text(value),
            SpreadValue::Expression {
                literal: Some(Confident::Num(value)),
                ..
            } => text(&format_number(*value)),
            SpreadValue::Expression { jsx: true, .. } => return None,
            SpreadValue::Expression { value, .. } => {
                self.request("ssrElementAttribute");
                return Some(TailPart::Attribute {
                    key: key.to_owned(),
                    value: *value,
                    span,
                });
            }
        }
        Some(TailPart::Text(ascii_attributes(markup)))
    }

    /// The children (Babel's `createElement` children): text decoded and escaped, a static
    /// expression as a template of one part, a hole's value or a component's call escaped (and
    /// boxed in markers in hydratable output with several children), a native element lowered
    /// in place, not as a template of its own.
    fn spread_children(
        &mut self,
        element: &'p Element,
        raw: bool,
    ) -> Result<Vec<SpreadChild<'p>>, Refusal> {
        let markers = self.emitter.options.hydratable && element.flags.several_children;
        // A raw-text element's markup is registered unconverted.
        let raw_text = raw_text_close(&element.tag).is_some();
        let mut children = Vec::with_capacity(element.children.len());
        let boxed = |children: &mut Vec<SpreadChild<'p>>, span, value: Init<'p>| {
            if markers {
                children.push(SpreadChild::Marker {
                    text: "<!--$-->",
                    span,
                });
                children.push(SpreadChild::Value(value));
                children.push(SpreadChild::Marker {
                    text: "<!--/-->",
                    span,
                });
            } else {
                children.push(SpreadChild::Value(value));
            }
        };
        for child in &element.children {
            match child {
                PlanNode::Text { value, span } => {
                    let text = solid_plan::text::decode_html_entities(value);
                    let text = if raw {
                        text
                    } else {
                        solid_html::escape_text_value(&text)
                    };
                    if !text.is_empty() {
                        children.push(SpreadChild::Text { text, span: *span });
                    }
                }
                PlanNode::Insert(insert) => match &insert.folded {
                    Some(value) if !insert.spread => {
                        let text = value.clone().into_text();
                        let text = if raw {
                            text
                        } else {
                            solid_html::escape_text_value(&text)
                        };
                        if text.is_empty() {
                            continue;
                        }
                        let (name, _) = self.register(vec![text], raw_text);
                        children.push(SpreadChild::Template {
                            name,
                            span: insert.span,
                        });
                    }
                    _ => {
                        let value = self.child(insert, raw, None)?;
                        boxed(&mut children, insert.span, value);
                    }
                },
                PlanNode::Component(component) => {
                    let layout = self.component(component)?;
                    let value = Init::Component {
                        layout: Box::new(layout),
                        escape: !raw,
                        select: None,
                    };
                    boxed(&mut children, component.span, value);
                }
                PlanNode::Element(child) => {
                    children.push(SpreadChild::Node(self.in_place(child, false, raw_text)?));
                }
                PlanNode::Fragment(fragment) => {
                    return Err(Refusal::Error(Diagnostic::error(
                        "solid/fragment-child",
                        fragment.span,
                        format!(
                            "Fragments can only be used top level in JSX. Not used under a <{}>.",
                            element.tag
                        ),
                    )));
                }
                PlanNode::Foreign(_) => {
                    return Err(
                        Unsupported::internal(element.span, "foreign child of an element").into(),
                    );
                }
            }
        }
        Ok(children)
    }
}

/// `onX` with an uppercase `X`: an event handler.
fn is_event_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 2 && bytes[0] == b'o' && bytes[1] == b'n' && bytes[2].is_ascii_uppercase()
}
