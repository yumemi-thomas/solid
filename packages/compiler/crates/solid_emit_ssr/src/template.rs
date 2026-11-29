//! A template under construction: its string parts, which the root's values join at runtime,
//! and what `validate` and the ASCII conversion read of them.

/// The parts of a template; there is one more part than the root has values.
pub(crate) struct Parts {
    pub(crate) parts: Vec<String>,
    /// Static `innerHTML` markup spliced into a part, as (part, byte range): opaque to
    /// `validate`, as the DOM's property write is.
    opaque: Vec<(usize, std::ops::Range<usize>)>,
}

impl Parts {
    /// `<tag`.
    pub(crate) fn open(tag: &str) -> Self {
        let mut part = String::with_capacity(tag.len() + 16);
        part.push('<');
        part.push_str(tag);
        Self {
            parts: vec![part],
            opaque: Vec::new(),
        }
    }

    pub(crate) fn current(&mut self) -> &mut String {
        self.parts.last_mut().expect("a template has a part")
    }

    pub(crate) fn push_str(&mut self, text: &str) {
        self.current().push_str(text);
    }

    /// A value goes here: the markup after it is a new part.
    #[allow(dead_code)]
    pub(crate) fn hole(&mut self) {
        self.parts.push(String::new());
    }

    /// Markup `validate` does not read (static `innerHTML`).
    #[allow(dead_code)]
    pub(crate) fn push_opaque(&mut self, text: &str) {
        let part = self.parts.len() - 1;
        let current = self.current();
        let start = current.len();
        current.push_str(text);
        let end = current.len();
        self.opaque.push((part, start..end));
    }

    /// The `validate` input, shaped like the DOM's closed-tags variant: tags keep only their
    /// names (attribute holes drop with the attributes), content holes join as nothing, and
    /// `innerHTML` markup is skipped. The flag says whether a content hole exists.
    pub(crate) fn validation_markup(&self) -> (String, bool) {
        enum State {
            Content,
            Tag(Option<String>),
            Quoted(Option<String>, char),
            Comment,
            Raw(String),
        }
        let mut html = String::new();
        let mut content_holes = false;
        let mut state = State::Content;
        for (index, part) in self.parts.iter().enumerate() {
            if index > 0 && matches!(state, State::Content) {
                content_holes = true;
            }
            let mut text = part.clone();
            let mut ranges: Vec<_> = self
                .opaque
                .iter()
                .filter(|(owner, _)| *owner == index)
                .map(|(_, range)| range.clone())
                .collect();
            ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
            for range in ranges {
                text.replace_range(range, "");
            }
            let mut cursor = 0;
            while let Some(ch) = text[cursor..].chars().next() {
                let rest = &text[cursor..];
                cursor += ch.len_utf8();
                state = match state {
                    State::Content if rest.starts_with("<!--") => {
                        html.push_str("<!--");
                        cursor += 3;
                        State::Comment
                    }
                    State::Content
                        if ch == '<'
                            && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) =>
                    {
                        let name_end = rest[1..]
                            .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                            .map_or(rest.len(), |end| end + 1);
                        let name = rest[1..name_end].to_ascii_lowercase();
                        cursor += name_end - 1;
                        html.push('<');
                        html.push_str(&name);
                        // Raw-text and RCDATA contents never parse as markup.
                        let raw =
                            matches!(name.as_str(), "script" | "style" | "textarea" | "title")
                                .then_some(name);
                        State::Tag(raw)
                    }
                    State::Content => {
                        html.push(ch);
                        State::Content
                    }
                    State::Tag(raw) if ch == '"' || ch == '\'' => State::Quoted(raw, ch),
                    State::Tag(raw) if ch == '>' => {
                        html.push('>');
                        raw.map_or(State::Content, State::Raw)
                    }
                    State::Tag(raw) => State::Tag(raw),
                    State::Quoted(raw, quote) if ch == quote => State::Tag(raw),
                    State::Quoted(raw, quote) => State::Quoted(raw, quote),
                    State::Comment => {
                        html.push(ch);
                        if html.ends_with("-->") {
                            State::Content
                        } else {
                            State::Comment
                        }
                    }
                    State::Raw(name)
                        if ch == '<'
                            && rest[1..].starts_with('/')
                            && rest[2..]
                                .get(..name.len())
                                .is_some_and(|tag| tag.eq_ignore_ascii_case(&name)) =>
                    {
                        html.push('<');
                        State::Content
                    }
                    State::Raw(name) => {
                        html.push(ch);
                        State::Raw(name)
                    }
                };
            }
        }
        (html, content_holes)
    }
}

/// The template as registered: characters above U+00FF outside tags, comments and raw text
/// become `&#N;`, which keeps the runtime's strings one-byte in V8. The state carries across
/// parts, since a hole can split a tag or a raw-text body.
pub(crate) fn ascii_parts(parts: Vec<String>) -> Vec<String> {
    if parts.iter().all(|part| is_one_byte(part)) {
        return parts;
    }
    convert(&parts, Ascii::Text)
}

/// A spread element's baked attributes (` key="value"`), converted as inside a tag.
pub(crate) fn ascii_attributes(markup: String) -> String {
    if is_one_byte(&markup) {
        return markup;
    }
    let state = Ascii::Tag {
        raw: None,
        value: false,
    };
    convert(std::slice::from_ref(&markup), state)
        .pop()
        .unwrap_or_default()
}

fn convert(parts: &[String], mut state: Ascii) -> Vec<String> {
    parts
        .iter()
        .map(|part| {
            let mut out = String::with_capacity(part.len());
            let mut i = 0;
            while i < part.len() {
                let rest = &part[i..];
                let ch = rest.chars().next().expect("not at the end");
                let mut len = ch.len_utf8();
                match state {
                    Ascii::Text => {
                        let open = [
                            ("<!--", "-->"),
                            ("<![CDATA[", "]]>"),
                            ("<!", ">"),
                            ("<?", ">"),
                        ]
                        .into_iter()
                        .find(|(open, _)| rest.starts_with(open));
                        if let Some((open, end)) = open {
                            state = Ascii::Preserve(end);
                            len = open.len();
                        } else if ch == '<' {
                            let after = &rest[1..];
                            let closing = after.starts_with('/');
                            let name = if closing { &after[1..] } else { after };
                            if name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                                let name = name
                                    .split(|c: char| {
                                        c.is_ascii_whitespace() || c == '/' || c == '>'
                                    })
                                    .next()
                                    .unwrap_or_default()
                                    .to_ascii_lowercase();
                                state = Ascii::Tag {
                                    raw: if closing { None } else { raw_text_close(&name) },
                                    value: false,
                                };
                            } else if closing {
                                state = Ascii::Preserve(">");
                                len = 2;
                            }
                        }
                        if len == ch.len_utf8() {
                            push_ascii(&mut out, ch);
                        } else {
                            out.push_str(&rest[..len]);
                        }
                    }
                    Ascii::Tag { raw, value } => {
                        if value && (ch == '"' || ch == '\'') {
                            state = Ascii::Quoted { quote: ch, raw };
                        } else if ch == '>' {
                            state = raw.map_or(Ascii::Text, |close| Ascii::Raw {
                                close,
                                escaped: false,
                            });
                        } else if ch == '=' || (value && ch.is_ascii_whitespace()) {
                            state = Ascii::Tag { raw, value: true };
                        } else {
                            state = Ascii::Tag { raw, value: false };
                        }
                        out.push(ch);
                    }
                    Ascii::Quoted { quote, raw } => {
                        if ch == quote {
                            state = Ascii::Tag { raw, value: false };
                        }
                        push_ascii(&mut out, ch);
                    }
                    Ascii::Preserve(end) => {
                        if rest.starts_with(end) {
                            state = Ascii::Text;
                            len = end.len();
                        }
                        out.push_str(&rest[..len]);
                    }
                    Ascii::Raw { close, escaped } => {
                        if close == "</script" && rest.starts_with("<!--") {
                            state = Ascii::Raw {
                                close,
                                escaped: true,
                            };
                        } else if !escaped
                            && !close.is_empty()
                            && rest.len() >= close.len()
                            && rest.as_bytes()[..close.len()].eq_ignore_ascii_case(close.as_bytes())
                            && ends_tag_name(rest[close.len()..].chars().next())
                        {
                            state = Ascii::Tag {
                                raw: None,
                                value: false,
                            };
                        }
                        out.push(ch);
                    }
                }
                i += len;
            }
            out
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Ascii {
    Text,
    Tag {
        raw: Option<&'static str>,
        /// Only a quote right after `=` opens a quoted value.
        value: bool,
    },
    Quoted {
        quote: char,
        raw: Option<&'static str>,
    },
    /// Comments, CDATA and bogus comments, kept as written up to the end marker.
    Preserve(&'static str),
    Raw {
        close: &'static str,
        /// `<!--` in a script can start the double-escaped state, where `</script>` does not
        /// close it.
        escaped: bool,
    },
}

/// Browsers do not decode references in raw-text bodies, so those keep their characters.
pub(crate) fn raw_text_close(name: &str) -> Option<&'static str> {
    match name {
        "script" => Some("</script"),
        "style" => Some("</style"),
        "noscript" => Some("</noscript"),
        "iframe" => Some("</iframe"),
        "noembed" => Some("</noembed"),
        "noframes" => Some("</noframes"),
        "xmp" => Some("</xmp"),
        // `<plaintext>` has no end tag.
        "plaintext" => Some(""),
        _ => None,
    }
}

fn ends_tag_name(next: Option<char>) -> bool {
    next.is_none_or(|c| c.is_ascii_whitespace() || c == '/' || c == '>')
}

/// Latin-1 already keeps a V8 string one-byte, and `&#128;`-`&#159;` decode to other
/// characters.
fn is_one_byte(text: &str) -> bool {
    text.chars().all(|ch| (ch as u32) <= 0xff)
}

fn push_ascii(out: &mut String, ch: char) {
    if (ch as u32) <= 0xff {
        out.push(ch);
    } else {
        out.push_str(&format!("&#{};", ch as u32));
    }
}
