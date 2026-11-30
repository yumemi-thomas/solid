//! The fact layer's answers on the probes, against a golden file: every JSX classification
//! (`solid_semantic::JsxFacts`) and every static value read at an identifier
//! (`solid_semantic::StaticValues`), for the DOM's timing (a statement's bindings learned after
//! it), SSR's (before it) and a custom static marker. They were recorded from the rebuild when
//! `solid-diff --facts` last showed them equal to what legacy asked (`docs/legacy-removal.md`
//! §4.3), so a moved answer is a change to the facts every mode reads, which the snapshot shows
//! only through the outputs.
//!
//! The golden file holds one hash of the answers per probe and mode (as `snapshot.tsv` does for
//! outcomes); a moved one fails with the probe's answers now. `SOLID_DIFF_UPDATE_FACTS=1 cargo
//! test -p solid_diff --test facts` rewrites it after an intended change.

use std::fmt::Write as _;

use oxc_ast::AstKind;
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use solid_diff::{Input, InputKind};
use solid_semantic::{CollectAt, Facts, Needs, Options, Visible, analyze};

/// The modes: a name, when a statement's bindings are learned, and the static marker.
const MODES: [(&str, CollectAt, &str); 3] = [
    ("dom", CollectAt::StatementEnd, "@static"),
    ("ssr", CollectAt::StatementStart, "@static"),
    ("dom/static-marker", CollectAt::StatementEnd, "@once"),
];

fn golden_file() -> std::path::PathBuf {
    solid_diff::compiler_dir().join("crates/solid_diff/facts.golden")
}

/// Every answer the facts give about `input`'s nodes, one line each, in source order, per mode.
fn answers(input: &Input) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let allocator = oxc_allocator::Allocator::default();
    let document = solid_kernel::Document::new(&input.source, &input.filename);
    let Ok(mut module) = solid_syntax::parse(&allocator, &document) else {
        return out;
    };
    solid_syntax::normalize_jsx_attribute_values(&allocator, &mut module.program);
    for (mode, collect_at, marker) in MODES {
        let facts = analyze(
            &module,
            Needs::JSX | Needs::STATIC_VALUES | Needs::SHOW,
            &Options {
                static_marker: marker,
                built_ins: &solid_compile::DEFAULT_BUILT_INS,
                lower_show: Some("@solidjs/web"),
                collect_at,
                ..Options::default()
            },
        );
        let mut walk = Walk {
            facts: &facts,
            lines: Vec::new(),
        };
        walk.visit_program(&module.program);
        let mut text = String::new();
        for line in walk.lines {
            let _ = writeln!(text, "{line}");
        }
        out.push((mode, text));
    }
    out
}

struct Walk<'f> {
    facts: &'f Facts,
    lines: Vec<String>,
}

impl<'a> Visit<'a> for Walk<'_> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        let id = kind.node_id();
        let span = kind.span();
        if let Some(dynamic) = self.facts.jsx().get(id) {
            let flag = |on: bool, name: &str| if on { name } else { "-" }.to_owned();
            self.lines.push(format!(
                "{}-{}\t{:?}\tjsx {} {} {} {} {}",
                span.start,
                span.end,
                kind.ty(),
                flag(dynamic.with_tags, "with-tags"),
                flag(dynamic.without_tags, "without-tags"),
                flag(dynamic.marked, "marked"),
                flag(dynamic.has_jsx, "has-jsx"),
                flag(dynamic.opens_marked, "opens-marked"),
            ));
        }
        if let AstKind::IdentifierReference(_) = kind
            && let Some(visible) = self.facts.static_values().get(id)
        {
            let answer = match visible {
                Visible::Unknown => "unknown".to_owned(),
                visible => format!("{:?} {:?}", visible.value(), visible.flag()),
            };
            self.lines.push(format!(
                "{}-{}\tIdentifierReference\tvalue {answer}",
                span.start, span.end
            ));
        }
    }
}

#[test]
fn the_facts_on_the_probes_are_the_golden_ones() {
    let probes: Vec<Input> = solid_diff::inputs::discover()
        .into_iter()
        .filter(|input| input.path.components().any(|c| c.as_os_str() == "probes"))
        .filter(|input| input.kind == InputKind::Jsx)
        .collect();
    assert!(probes.len() >= 250, "only {} probes", probes.len());
    let mut recorded = String::new();
    let mut texts = std::collections::HashMap::new();
    for probe in &probes {
        for (mode, text) in answers(probe) {
            let key = format!("{}\t{mode}", probe.filename);
            let hash = solid_diff::snapshot::fnv1a(&[&text]);
            let _ = writeln!(recorded, "{key}\t{hash:016x}");
            texts.insert(key, text);
        }
    }
    let file = golden_file();
    if std::env::var_os("SOLID_DIFF_UPDATE_FACTS").is_some() {
        std::fs::write(&file, &recorded).expect("write the golden facts");
        return;
    }
    let golden = std::fs::read_to_string(&file).expect("the golden facts");
    let moved = solid_diff::snapshot::compare(&golden, &recorded);
    if let Some(first) = moved.first() {
        let key = format!("{}\t{}", first.task, first.path);
        panic!(
            "the facts moved on {} (probe, mode) pairs: {:?}\n{key} now:\n{}",
            moved.len(),
            moved
                .iter()
                .map(|m| format!("{} {}", m.task, m.path))
                .collect::<Vec<_>>(),
            texts.get(&key).map_or("<no answers>", String::as_str)
        );
    }
}
