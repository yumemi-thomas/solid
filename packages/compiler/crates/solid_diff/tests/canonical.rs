//! The canonical form (`solid_diff::canonical`): numbering is taken out, nothing else is.

use oxc_allocator::Allocator;
use oxc_parser::{Kind, Parser, config::TokensParserConfig};
use oxc_sourcemap::SourceMapBuilder;
use oxc_span::SourceType;
use rustc_hash::FxHashMap;
use solid_diff::{Compiler, Outcome, Rebuilt, all_tasks, canonical, canonical_equal, inputs};

fn code(code: &str) -> Outcome {
    Outcome {
        code: code.to_owned(),
        ..Outcome::default()
    }
}

fn same(a: &str, b: &str) {
    let (x, y) = (canonical(&code(a), "a.tsx"), canonical(&code(b), "a.tsx"));
    assert_eq!(x.code, y.code, "\n--- a\n{a}\n--- b\n{b}");
}

fn different(a: &str, b: &str) {
    assert!(
        !canonical_equal(&code(a), &code(b), "a.tsx"),
        "compared equal:\n--- a\n{a}\n--- b\n{b}\n--- canonical\n{}",
        canonical(&code(a), "a.tsx").code
    );
}

const DOM: &str = r#"import { template as _$template } from "@solidjs/web";
import { insert as _$insert } from "@solidjs/web";
import { delegateEvents as _$delegateEvents } from "@solidjs/web";
var _tmpl$ = /* @__PURE__ */ _$template(`<div>`), _tmpl$2 = /* @__PURE__ */ _$template(`<span>`);
var _m$ = Symbol();
export const a = () => {
	var _el$ = _tmpl$();
	_el$.$$click = f;
	_$insert(_el$, () => {
		var _el$2 = _tmpl$2();
		_el$2.$$input = g;
		return _el$2;
	});
	return _el$;
};
export const b = (_v$, _v$2) => (_m$, h(_v$, _v$2));
_$delegateEvents(["click", "input"]);
"#;

#[test]
fn numbering_and_prelude_order_compare_equal() {
    // Other numbers, the imports and templates in another order and split differently, the
    // delegated events reversed.
    same(
        DOM,
        r#"import { delegateEvents as _$delegateEvents } from "@solidjs/web";
import { template as _$template } from "@solidjs/web";
import { insert as _$insert } from "@solidjs/web";
var _m$4 = Symbol();
var _tmpl$7 = /* @__PURE__ */ _$template(`<span>`);
var _tmpl$3 = /* @__PURE__ */ _$template(`<div>`);
export const a = () => {
	var _el$9 = _tmpl$3();
	_el$9.$$click = f;
	_$insert(_el$9, () => {
		var _el$10 = _tmpl$7();
		_el$10.$$input = g;
		return _el$10;
	});
	return _el$9;
};
export const b = (_v$5, _v$) => (_m$4, h(_v$5, _v$));
_$delegateEvents(["input", "click"]);
"#,
    );
    // SSR `Scope.push` temps: a bare `var` list in another order.
    same(
        "var _v$, _v$2;\nexport default (_v$ = e(a), _v$2 = e(b), s(_tmpl$, _v$, _v$2));",
        "var _v$8, _v$3;\nexport default (_v$3 = e(a), _v$8 = e(b), s(_tmpl$5, _v$3, _v$8));",
    );
}

#[test]
fn bases_do_not_alias() {
    // `_el$` and `_v$` are counted apart: trading one base for another is a difference.
    different("f(_el$, _v$);", "f(_el$, _el$2);");
    // Strings and template text are never renamed.
    different("f(_el$, \"_el$\");", "f(_el$, \"_el$2\");");
    different("f(_el$, `_el$`);", "f(_el$2, `_el$2`);");
    // A helper alias is not a generated name.
    different("_$insert(_el$);", "_$insert2(_el$);");
}

#[test]
fn real_differences_compare_different() {
    let swap = |from: &str, to: &str| DOM.replacen(from, to, 1);
    // Two template bodies swapped.
    different(
        DOM,
        &swap(
            "`<div>`), _tmpl$2 = /* @__PURE__ */ _$template(`<span>`",
            "`<span>`), _tmpl$2 = /* @__PURE__ */ _$template(`<div>`",
        ),
    );
    // Two statements swapped.
    different(
        DOM,
        &swap(
            "\tvar _el$ = _tmpl$();\n\t_el$.$$click = f;",
            "\t_el$.$$click = f;\n\tvar _el$ = _tmpl$();",
        ),
    );
    // Evaluation order: the same calls, the other way round.
    different("a(_el$);\nb(_el$2);", "b(_el$2);\na(_el$);");
    // One literal changed.
    different(DOM, &swap("$$click = f", "$$click = F"));
    different(DOM, &swap("\"click\", \"input\"", "\"click\", \"keydown\""));
    // A template used where another was.
    different(
        DOM,
        &swap("var _el$2 = _tmpl$2();", "var _el$2 = _tmpl$();"),
    );
}

/// A map of `code` with one mapping per entry: (generated line, column) → (original line,
/// column).
fn map(mappings: &[(u32, u32, u32, u32)]) -> String {
    let mut builder = SourceMapBuilder::default();
    let source = builder.add_source_and_content("a.tsx", "source");
    for &(line, column, src_line, src_column) in mappings {
        builder.add_token(line, column, src_line, src_column, Some(source), None);
    }
    builder.into_sourcemap().to_json_string()
}

fn with_map(code: &str, mappings: &[(u32, u32, u32, u32)]) -> Outcome {
    Outcome {
        code: code.to_owned(),
        map: Some(map(mappings)),
        ..Outcome::default()
    }
}

#[test]
fn maps_compare_as_multisets_of_canonical_tokens() {
    // `_el$9` → `_el$10` shifts the columns after it, and the template moves a line down.
    let a = with_map(
        "var _tmpl$ = t(`<a>`);\nvar _el$9 = _tmpl$(), x = y;\n",
        &[(1, 4, 0, 10), (1, 22, 0, 20), (1, 26, 0, 30)],
    );
    let b = with_map(
        "var _tmpl$4 = t(`<b>`);\nvar _tmpl$5 = t(`<a>`);\nvar _el$10 = _tmpl$5(), x = y;\n",
        &[(2, 4, 0, 10), (2, 24, 0, 20), (2, 28, 0, 30)],
    );
    // The codes differ (`<b>` is new), but the maps hold the same mappings.
    assert_eq!(canonical(&a, "a.tsx").map, canonical(&b, "a.tsx").map);
    // A mapping to another original position is a difference.
    let c = with_map(
        "var _tmpl$ = t(`<a>`);\nvar _el$9 = _tmpl$(), x = y;\n",
        &[(1, 4, 0, 10), (1, 22, 0, 21), (1, 26, 0, 30)],
    );
    assert_ne!(canonical(&a, "a.tsx").map, canonical(&c, "a.tsx").map);
    // So is the same original position on another token.
    let d = with_map(
        "var _tmpl$ = t(`<a>`);\nvar _el$9 = _tmpl$(), x = y;\n",
        &[(1, 4, 0, 10), (1, 26, 0, 20), (1, 22, 0, 30)],
    );
    assert_ne!(canonical(&a, "a.tsx").map, canonical(&d, "a.tsx").map);
}

/// A small deterministic generator, so a failure replays.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

/// `code` with its generated names permuted at random within each base and number width (so
/// columns, and the map, still hold), and, when `move_lines`, the top-level template and
/// helper-import lines each shuffled among their own places.
fn permute(code: &str, filename: &str, rng: &mut Lcg, move_lines: bool) -> String {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(filename).unwrap_or_else(|_| SourceType::tsx());
    let parsed = Parser::new(&allocator, code, source_type)
        .with_config(TokensParserConfig)
        .parse();
    assert!(!parsed.fatal_error);
    let generated = |name: &str| {
        let rest = name.strip_prefix('_')?;
        let dollar = rest.find('$')?;
        let (base, digits) = (&rest[..dollar], &rest[dollar + 1..]);
        (!base.is_empty()
            && base.bytes().all(|b| b.is_ascii_alphabetic())
            && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| (base.to_owned(), digits.len()))
    };
    let mut groups: FxHashMap<(String, usize), Vec<&str>> = FxHashMap::default();
    let names: Vec<_> = parsed
        .tokens
        .iter()
        .filter(|token| token.kind() == Kind::Ident)
        .map(|token| (token.start() as usize, token.end() as usize))
        .filter_map(|(start, end)| Some(((start, end), generated(&code[start..end])?)))
        .collect();
    for ((start, end), group) in &names {
        let list = groups.entry(group.clone()).or_default();
        if !list.contains(&&code[*start..*end]) {
            list.push(&code[*start..*end]);
        }
    }
    let mut keys: Vec<_> = groups.keys().cloned().collect();
    keys.sort();
    let mut renamed: FxHashMap<&str, &str> = FxHashMap::default();
    for key in keys {
        let from = &groups[&key];
        let mut to = from.clone();
        rng.shuffle(&mut to);
        renamed.extend(from.iter().copied().zip(to));
    }
    let mut out = String::new();
    let mut at = 0;
    for ((start, end), _) in &names {
        out.push_str(&code[at..*start]);
        out.push_str(renamed[&code[*start..*end]]);
        at = *end;
    }
    out.push_str(&code[at..]);
    if !move_lines {
        return out;
    }
    let mut lines: Vec<&str> = out.split('\n').collect();
    let template = |line: &str| line.starts_with("var _tmpl$") && line.ends_with(';');
    let import =
        |line: &str| line.starts_with("import {") && line.contains(" as _$") && !line.contains(',');
    for movable in [&template as &dyn Fn(&str) -> bool, &import] {
        let places: Vec<usize> = (0..lines.len()).filter(|i| movable(lines[*i])).collect();
        let mut moved: Vec<&str> = places.iter().map(|i| lines[*i]).collect();
        rng.shuffle(&mut moved);
        for (place, line) in places.into_iter().zip(moved) {
            lines[place] = line;
        }
    }
    lines.join("\n")
}

#[test]
fn random_renumbering_of_real_outputs_compares_equal() {
    let tasks = all_tasks();
    let inputs: Vec<_> = inputs::discover()
        .into_iter()
        .filter(|input| {
            input
                .path
                .to_string_lossy()
                .contains("crates/solid_diff/probes/")
        })
        .collect();
    assert!(inputs.len() > 100, "the probes");
    let mut rng = Lcg(0x5eed);
    let (mut compared, mut changed) = (0, 0);
    for name in [
        "jsx/dom",
        "jsx/dom-hydratable",
        "jsx/ssr",
        "jsx/ssr-hydratable",
        "jsx/universal",
        "jsx/dynamic",
        "jsx/dom/source-map",
        "jsx/ssr/source-map",
    ] {
        let task = tasks.iter().find(|task| task.name == name).expect(name);
        let with_map = name.ends_with("source-map");
        for input in inputs.iter().filter(|input| task.applies_to(input)) {
            let outcome = Rebuilt.run(task, input);
            if outcome.error.is_some() {
                continue;
            }
            let permuted = Outcome {
                code: permute(&outcome.code, &input.filename, &mut rng, !with_map),
                ..outcome.clone()
            };
            compared += 1;
            changed += usize::from(permuted.code != outcome.code);
            let (a, b) = (
                canonical(&outcome, &input.filename),
                canonical(&permuted, &input.filename),
            );
            assert_eq!(
                a.code,
                b.code,
                "{name} {}:\n--- permuted\n{}",
                input.path.display(),
                permuted.code
            );
            assert_eq!(a.map, b.map, "{name} {}: map", input.path.display());
        }
    }
    assert!(
        changed * 2 > compared,
        "the permutation changed {changed} of {compared} outputs"
    );
}
