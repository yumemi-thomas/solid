//! Random JSX modules: a small grammar of the constructs the transform lowers, and mutations of
//! existing sources. Everything is driven by [`Rng`], so a seed names an input exactly.

/// SplitMix64: small, fast, and the same on every platform.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The generator for iteration `index` of a run seeded with `seed`, independent of the
    /// others (so runs split across threads stay reproducible).
    pub fn for_iteration(seed: u64, index: u64) -> Self {
        let mut rng = Self(seed ^ index.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        rng.next_u64();
        rng
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..n` (`n > 0`).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    /// True with probability `1 / n`.
    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const NATIVE: &[&str] = &[
    "div",
    "span",
    "a",
    "b",
    "i",
    "ul",
    "li",
    "textarea",
    "input",
    "img",
    "br",
    "button",
    "label",
    "h1",
    "section",
    "pre",
    "template",
    "slot",
    "svg",
    "circle",
    "g",
    "my-element",
    "video",
    "details",
    "summary",
];

/// Tags whose content a browser restructures, so random children often make the validator's
/// error: picked rarely.
const STRUCTURED: &[&str] = &[
    "p",
    "table",
    "tr",
    "td",
    "tbody",
    "select",
    "option",
    "foreignObject",
    "math",
    "noscript",
    "script",
    "style",
    "html",
    "head",
    "body",
];

const VOID: &[&str] = &["input", "img", "br", "circle"];

const COMPONENTS: &[&str] = &["Comp", "Other", "props.as", "Ui.Button", "Comp"];

const WORDS: &[&str] = &[
    "hello",
    "world",
    " ",
    "  ",
    "\n    ",
    "&amp;",
    "&nbsp;",
    "&#123;",
    "&lt;b&gt;",
    "h\u{e9}llo",
    "\u{2713}",
    "\u{1f600}",
    "a{b",
    "x\"y",
    "it's",
    "\\n",
    "1 < 2",
    "</",
    "--",
    "${x}",
];

const ATOMS: &[&str] = &[
    "props.a",
    "props.b()",
    "count()",
    "x",
    "label",
    "\"text\"",
    "'q'",
    "1",
    "0",
    "true",
    "null",
    "undefined",
    "props.a ?? \"d\"",
    "props.a?.b",
    "`t${x}`",
    "/*@static*/ props.a",
    "props.list.length",
    "count() + 1",
    "!props.on",
    "fn()",
    "this.name",
    "item",
    "{ a: 1 }",
    "[1, 2]",
];

/// A random `.tsx` module.
pub fn module(rng: &mut Rng) -> String {
    let mut g = Gen {
        rng,
        depth: 0,
        out: String::new(),
    };
    g.module();
    g.out
}

struct Gen<'r> {
    rng: &'r mut Rng,
    depth: usize,
    out: String,
}

impl Gen<'_> {
    fn module(&mut self) {
        if self.rng.one_in(3) {
            self.out.push_str("/** @jsxImportSource solid-js */\n");
        }
        if !self.rng.one_in(4) {
            let names = [
                "Show", "For", "Switch", "Match", "Index", "Errored", "Loading", "Dynamic",
            ];
            let count = 1 + self.rng.below(names.len());
            let start = self.rng.below(names.len());
            let picked: Vec<_> = (0..count)
                .map(|i| names[(start + i) % names.len()])
                .collect();
            let mut picked = picked;
            picked.sort_unstable();
            picked.dedup();
            let source = *self.rng.pick(&["solid-js", "@solidjs/web", "./mine"]);
            self.out.push_str(&format!(
                "import {{ {} }} from \"{source}\";\n",
                picked.join(", ")
            ));
        }
        if self.rng.one_in(2) {
            self.out
                .push_str("import { Comp, Other, Ui } from \"./ui\";\n");
        }
        self.out.push_str(
            "const x = 1, label = \"l\", item = 2;\nconst [count, setCount] = createSignal(0);\n",
        );
        if self.rng.one_in(4) {
            self.out.push_str("const For = (p) => p.children;\n");
        }
        let statements = 1 + self.rng.below(4);
        for n in 0..statements {
            self.statement(n);
        }
    }

    fn statement(&mut self, n: usize) {
        match self.rng.below(8) {
            0 | 1 => {
                self.out
                    .push_str(&format!("export function C{n}(props) {{\n"));
                if self.rng.one_in(2) {
                    self.out.push_str("  const local = props.a;\n  let el;\n");
                }
                self.out.push_str("  return ");
                self.root();
                self.out.push_str(";\n}\n");
            }
            2 => {
                self.out
                    .push_str(&format!("export const C{n} = (props) => "));
                self.root();
                self.out.push_str(";\n");
            }
            3 => {
                self.out.push_str(&format!("export const v{n} = "));
                self.root();
                self.out.push_str(";\n");
            }
            4 => {
                self.out.push_str(&format!(
                    "export class W{n} {{\n  name = \"w\";\n  render() {{\n    return "
                ));
                self.root();
                self.out.push_str(";\n  }\n}\n");
            }
            5 => {
                self.out.push_str("render(() => ");
                self.root();
                self.out.push_str(", document.body);\n");
            }
            6 => {
                self.out
                    .push_str(&format!("export const v{n} = props.ok ? "));
                self.root();
                self.out.push_str(" : ");
                self.root();
                self.out.push_str(";\n");
            }
            _ => {
                self.out.push_str(&format!(
                    "export const list{n} = (props) => props.list.map((item) => "
                ));
                self.root();
                self.out.push_str(");\n");
            }
        }
    }

    fn root(&mut self) {
        self.depth = 0;
        match self.rng.below(6) {
            0 => self.fragment(),
            1 => self.component(),
            2 => self.builtin(),
            _ => self.element(None),
        }
    }

    fn node(&mut self) {
        // `node` also stands in expression position, where text would not parse.
        if self.depth >= 4 {
            self.out.push_str("<b />");
            return;
        }
        // A fragment under a native element is a compile error: rare.
        match self.rng.below(30) {
            0 => self.fragment(),
            1..=3 => self.component(),
            4..=6 => self.builtin(),
            _ => self.element(None),
        }
    }

    fn element(&mut self, tag: Option<&str>) {
        let tag = tag.unwrap_or_else(|| {
            if self.rng.one_in(8) {
                self.rng.pick(STRUCTURED)
            } else {
                self.rng.pick(NATIVE)
            }
        });
        self.out.push('<');
        self.out.push_str(tag);
        self.native_attributes(tag);
        if VOID.contains(&tag) || self.rng.one_in(5) {
            self.out.push_str(" />");
            return;
        }
        self.out.push('>');
        self.children();
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }

    fn component(&mut self) {
        let name = *self.rng.pick(COMPONENTS);
        self.out.push('<');
        self.out.push_str(name);
        let count = self.rng.below(4);
        for _ in 0..count {
            self.out.push(' ');
            match self.rng.below(9) {
                0 => self.out.push_str("a=\"s\""),
                1 => {
                    self.out.push_str("b={");
                    self.expression();
                    self.out.push('}');
                }
                2 => self.out.push_str("{...props}"),
                3 => self.out.push_str("ref={el}"),
                4 => {
                    self.out.push_str("header={");
                    self.depth += 1;
                    self.node();
                    self.depth -= 1;
                    self.out.push('}');
                }
                5 => self.out.push_str("render={() => <i>r</i>}"),
                6 => self.out.push_str("children={label}"),
                7 => self.out.push_str("on:click={fn}"),
                _ => self.out.push_str("flag"),
            }
        }
        if self.rng.one_in(3) {
            self.out.push_str(" />");
            return;
        }
        self.out.push('>');
        self.children();
        self.out.push_str("</");
        self.out.push_str(name);
        self.out.push('>');
    }

    fn builtin(&mut self) {
        self.depth += 1;
        match self.rng.below(7) {
            0 => {
                self.out.push_str("<Show when={");
                self.expression();
                self.out.push('}');
                if self.rng.one_in(2) {
                    self.out.push_str(" fallback={");
                    self.node();
                    self.out.push('}');
                }
                if self.rng.one_in(2) {
                    self.out.push_str(" keyed");
                }
                self.out.push('>');
                if self.rng.one_in(2) {
                    self.out.push_str("{(v) => ");
                    self.element(None);
                    self.out.push('}');
                } else {
                    self.children();
                }
                self.out.push_str("</Show>");
            }
            1 => {
                self.out.push_str("<For each={props.list}>{(item, i) => ");
                self.element(Some("li"));
                self.out.push_str("}</For>");
            }
            2 => {
                self.out
                    .push_str("<Switch fallback={<b>none</b>}><Match when={");
                self.expression();
                self.out.push_str("}>");
                self.children();
                self.out.push_str("</Match><Match when={props.b}>");
                self.children();
                self.out.push_str("</Match></Switch>");
            }
            3 => {
                self.out.push_str("<Dynamic component={props.as} a={1}>");
                self.children();
                self.out.push_str("</Dynamic>");
            }
            4 => {
                self.out
                    .push_str("<Errored fallback={(e) => <p>{e().message}</p>}>");
                self.children();
                self.out.push_str("</Errored>");
            }
            5 => {
                self.out.push_str("<Loading fallback=\"wait\">");
                self.children();
                self.out.push_str("</Loading>");
            }
            _ => {
                self.out
                    .push_str("<Index each={props.list}>{(item) => <span>{item()}</span>}</Index>");
            }
        }
        self.depth -= 1;
    }

    fn fragment(&mut self) {
        self.out.push_str("<>");
        self.children();
        self.out.push_str("</>");
    }

    fn children(&mut self) {
        self.depth += 1;
        let count = self.rng.below(if self.depth > 3 { 2 } else { 5 });
        for _ in 0..count {
            if self.rng.one_in(4) {
                self.out.push_str("\n  ");
            }
            match self.rng.below(10) {
                0..=2 => self.text(),
                3..=5 => {
                    self.out.push('{');
                    self.expression();
                    self.out.push('}');
                }
                6 => self.out.push_str("{/* comment */}"),
                _ => self.node(),
            }
        }
        self.depth -= 1;
    }

    fn text(&mut self) {
        let count = 1 + self.rng.below(3);
        for _ in 0..count {
            let word = *self.rng.pick(WORDS);
            // `{`, `}`, `<` and `>` end JSX text.
            let word = word.replace(['{', '}', '<', '>'], "");
            self.out.push_str(&word);
        }
    }

    fn expression(&mut self) {
        if self.depth >= 4 {
            let atom = *self.rng.pick(ATOMS);
            self.out.push_str(atom);
            return;
        }
        self.depth += 1;
        match self.rng.below(12) {
            0 => {
                self.expression();
                self.out.push_str(" ? ");
                self.node();
                self.out.push_str(" : ");
                self.expression();
            }
            1 => {
                self.expression();
                self.out.push_str(" && ");
                self.node();
            }
            2 => {
                self.out.push_str("props.list.map((item) => ");
                self.node();
                self.out.push(')');
            }
            3 => {
                self.out.push_str("() => ");
                self.expression();
            }
            4 => {
                self.out.push_str("fn(");
                self.node();
                self.out.push(')');
            }
            5 => {
                self.out.push_str("(() => { const t = ");
                self.expression();
                self.out.push_str("; return t; })()");
            }
            _ => {
                let atom = *self.rng.pick(ATOMS);
                self.out.push_str(atom);
            }
        }
        self.depth -= 1;
    }

    fn native_attributes(&mut self, tag: &str) {
        let count = self.rng.below(4);
        for _ in 0..count {
            self.out.push(' ');
            match self.rng.below(30) {
                0 => self.out.push_str("id=\"a\""),
                1 => self.out.push_str("class=\"a b\""),
                2 => {
                    self.out.push_str("class={");
                    self.expression();
                    self.out.push('}');
                }
                3 => {
                    self.out.push_str("class={{ on: ");
                    self.expression();
                    self.out.push_str(", \"x-y\": true }}");
                }
                4 => self.out.push_str("class={[\"a\", { b: props.b }]}"),
                5 => self.out.push_str("style=\"color: red\""),
                6 => {
                    self.out.push_str("style={{ color: ");
                    self.expression();
                    self.out.push_str(", \"font-size\": \"1px\" }}");
                }
                7 => self.out.push_str("onClick={() => setCount(count() + 1)}"),
                8 => self.out.push_str("onClick={[fn, item]}"),
                9 => self.out.push_str("onInput={fn}"),
                10 => self.out.push_str("ref={el}"),
                11 => self.out.push_str("ref={(e) => fn(e)}"),
                12 => self.out.push_str("{...props}"),
                13 => self.out.push_str("disabled"),
                14 => {
                    self.out.push_str("value={");
                    self.expression();
                    self.out.push('}');
                }
                15 => self.out.push_str("checked={props.on}"),
                16 => {
                    self.out.push_str("textContent={");
                    self.expression();
                    self.out.push('}');
                }
                17 => self.out.push_str("innerHTML={props.html}"),
                18 => self.out.push_str("prop:value={props.v}"),
                19 => self.out.push_str("data-x=\"1\""),
                20 => {
                    self.out.push_str("aria-label={");
                    self.expression();
                    self.out.push('}');
                }
                21 => self.out.push_str("title=\"q&quot;uo\u{e9}te's\""),
                22 => self.out.push_str("tabindex={0}"),
                23 => self.out.push_str("for=\"x\""),
                24 => self.out.push_str("selected"),
                // A removed 1.x attribute is a compile error for the whole module: rare.
                25 if self.rng.one_in(8) => self.out.push_str("on:click={fn}"),
                26 if self.rng.one_in(8) => self.out.push_str("classList={{ a: true }}"),
                27 if self.rng.one_in(8) => self.out.push_str("use:tip"),
                25..=27 => self.out.push_str("draggable"),
                28 => self.out.push_str("$key={item}"),
                _ => {
                    if tag == "svg" || tag == "circle" || tag == "g" {
                        self.out.push_str("xlink:href=\"#a\"");
                    } else {
                        self.out.push_str("contenteditable");
                    }
                }
            }
        }
    }
}

const PUNCTUATION: &[&str] = &[
    "<",
    ">",
    "{",
    "}",
    "(",
    ")",
    "/",
    "\"",
    "'",
    "`",
    ";",
    "=",
    ",",
    ".",
    "@",
    "!",
    "?",
    "&",
    "\n",
    "</>",
    "<>",
    "{}",
    "/*@static*/ ",
    "...",
];

/// `source` with a few random edits: deletions, duplications, swaps, generated JSX spliced in
/// at a tag boundary, punctuation, and renamed identifiers.
pub fn mutate(rng: &mut Rng, source: &str) -> String {
    let mut text: Vec<char> = source.chars().collect();
    let edits = 1 + rng.below(3);
    for _ in 0..edits {
        let len = text.len();
        if len == 0 {
            break;
        }
        match rng.below(7) {
            0 => {
                let start = rng.below(len);
                let end = (start + 1 + rng.below(20)).min(len);
                text.drain(start..end);
            }
            1 => {
                let start = rng.below(len);
                let end = (start + 1 + rng.below(30)).min(len);
                let copy: Vec<char> = text[start..end].to_vec();
                let at = rng.below(len);
                text.splice(at..at, copy);
            }
            2 => {
                // Splice a generated element in at a `<` or a `>`.
                let anchors: Vec<usize> = text
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| matches!(c, '<' | '>'))
                    .map(|(i, _)| i)
                    .collect();
                if anchors.is_empty() {
                    continue;
                }
                let at = *rng.pick(&anchors);
                let at = if text[at] == '>' { at + 1 } else { at };
                let mut g = Gen {
                    rng,
                    depth: 2,
                    out: String::new(),
                };
                g.node();
                let snippet: Vec<char> = g.out.chars().collect();
                text.splice(at..at, snippet);
            }
            3 => {
                let at = rng.below(len + 1);
                let token: Vec<char> = rng.pick(PUNCTUATION).chars().collect();
                text.splice(at..at, token);
            }
            4 => {
                // Swap two lines.
                let source: String = text.iter().collect();
                let mut lines: Vec<&str> = source.split('\n').collect();
                if lines.len() > 2 {
                    let a = rng.below(lines.len());
                    let b = rng.below(lines.len());
                    lines.swap(a, b);
                }
                text = lines.join("\n").chars().collect();
            }
            5 => {
                // Rename one identifier occurrence.
                let starts: Vec<usize> = (0..len)
                    .filter(|&i| {
                        text[i].is_ascii_alphabetic() && (i == 0 || !text[i - 1].is_alphanumeric())
                    })
                    .collect();
                if starts.is_empty() {
                    continue;
                }
                let start = *rng.pick(&starts);
                let mut end = start;
                while end < len && (text[end].is_alphanumeric() || text[end] == '_') {
                    end += 1;
                }
                let name = *rng.pick(&[
                    "Show",
                    "For",
                    "props",
                    "this",
                    "children",
                    "ref",
                    "class",
                    "Comp",
                    "x",
                    "template",
                    "_el$",
                    "_$insert",
                    "arguments",
                    "undefined",
                ]);
                text.splice(start..end, name.chars());
            }
            _ => {
                // Wrap a span in a JSX expression container.
                let start = rng.below(len);
                let end = (start + 1 + rng.below(15)).min(len);
                text.insert(end, '}');
                text.insert(start, '{');
            }
        }
    }
    text.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_names_one_module() {
        let a = module(&mut Rng::for_iteration(7, 3));
        let b = module(&mut Rng::for_iteration(7, 3));
        let c = module(&mut Rng::for_iteration(7, 4));
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn mutation_is_deterministic() {
        let source = "export const a = <div class=\"x\">{props.a}</div>;\n";
        let a = mutate(&mut Rng::new(11), source);
        let b = mutate(&mut Rng::new(11), source);
        assert_eq!(a, b);
    }
}
