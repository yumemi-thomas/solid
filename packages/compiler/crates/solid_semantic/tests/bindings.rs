use oxc_allocator::Allocator;
use oxc_ast::ast::IdentifierReference;
use oxc_ast_visit::Visit;
use solid_kernel::Document;
use solid_semantic::{CollectAt, Needs, Options, StaticValue, Visible, analyze};

/// What every recorded identifier sees, by name, in visit order.
fn visible(source: &str, collect_at: CollectAt) -> Vec<(String, Visible)> {
    let allocator = Allocator::default();
    let document = Document::new(source, "test.tsx");
    let module = solid_syntax::parse(&allocator, &document).unwrap();
    let options = Options {
        collect_at,
        ..Options::default()
    };
    let facts = analyze(&module, Needs::STATIC_VALUES, &options);
    struct Walk<'f>(&'f solid_semantic::StaticValues, Vec<(String, Visible)>);
    impl<'a> Visit<'a> for Walk<'_> {
        fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
            if let Some(visible) = self.0.get(it.node_id()) {
                self.1.push((it.name.to_string(), visible.clone()));
            }
        }
    }
    let mut walk = Walk(facts.static_values(), Vec::new());
    walk.visit_program(&module.program);
    walk.1
}

fn value(source: &str, collect_at: CollectAt) -> Vec<Option<StaticValue>> {
    visible(source, collect_at)
        .into_iter()
        .map(|(_, visible)| visible.value().cloned())
        .collect()
}

fn text(value: &str) -> Option<StaticValue> {
    Some(StaticValue::String(value.to_owned()))
}

#[test]
fn a_binding_counts_once_its_statement_is_collected() {
    let source = r#"function f() { const a = "x", b = [<p>{a}</p>]; return <i>{a}</i>; }"#;
    assert_eq!(value(source, CollectAt::StatementEnd), [None, text("x")]);
    assert_eq!(
        value(source, CollectAt::StatementStart),
        [text("x"), text("x")]
    );
}

#[test]
fn an_unbound_name_reads_the_module_constant() {
    // `later` is declared after the root: no binding yet, so the module's constant answers.
    let source = r#"const early = () => <p>{later}</p>; const later = "module";"#;
    assert_eq!(value(source, CollectAt::StatementEnd), [text("module")]);
    // A parameter is a binding without a value: no fallback.
    let source = r#"const later = "module"; function f(later) { return <p>{later}</p>; }"#;
    assert_eq!(value(source, CollectAt::StatementEnd), [None]);
}

#[test]
fn lists_forget_lexical_bindings_and_hand_vars_up() {
    let source = r#"function f() {
        { const gone = "gone"; var kept = "kept"; }
        return <p>{gone}{kept}</p>;
    }"#;
    assert_eq!(value(source, CollectAt::StatementEnd), [None, text("kept")]);
}

#[test]
fn redeclarations_merge_and_the_last_binding_wins() {
    let source = r#"function f() { var a = "1"; var a = g(); return <p>{a}</p>; }"#;
    assert_eq!(value(source, CollectAt::StatementEnd), [text("1")]);
    let source = r#"function f(a) { { var a = "inner"; } return <p>{a}</p>; }"#;
    assert_eq!(value(source, CollectAt::StatementEnd), [text("inner")]);
}

#[test]
fn reassigned_names_never_fold() {
    let source = r#"let a = "x"; a = "y"; const b = <p>{a}</p>;"#;
    assert_eq!(value(source, CollectAt::StatementEnd), [None]);
}

#[test]
fn loop_heads_and_catch_parameters_are_not_bindings() {
    let source = r#"const item = "module";
        for (const item of list) { use(<p>{item}</p>); }
        try {} catch (item) { use(<i>{item}</i>); }"#;
    assert_eq!(
        value(source, CollectAt::StatementEnd),
        [text("module"), text("module")]
    );
}

#[test]
fn switch_cases_are_separate_lists() {
    let source = r#"function f(k) { switch (k) { case 1: const a = "one"; break; case 2: return <p>{a}</p>; } }"#;
    assert_eq!(value(source, CollectAt::StatementEnd), [None]);
}

#[test]
fn facts_follow_the_binding() {
    let source = r#"import * as ns from "m"; import x from "m";
        const f = () => 1; function g() {} const t = true;
        const root = <p a={ns} b={x} c={f} d={g} e={t} />;"#;
    let seen = visible(source, CollectAt::StatementEnd);
    let binding = |name: &str| {
        seen.iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, v)| v.binding().cloned())
            .unwrap()
    };
    assert!(binding("ns").namespace_import && binding("ns").is_const);
    assert!(binding("x").is_const && !binding("x").namespace_import);
    assert!(binding("f").is_function && binding("f").is_const);
    assert!(binding("g").is_function && !binding("g").is_const);
    assert_eq!(binding("t").flag, Some(true));
}

#[test]
fn shapes_legacy_saw_differently_follow_scoping() {
    // An earlier declarator is learned, whatever a later JSX declarator needs.
    let source = r#"function f() { const a = "x", e = <my-el />; return <p>{a}</p>; }"#;
    assert_eq!(
        visible(source, CollectAt::StatementEnd)[0].1.value(),
        text("x").as_ref()
    );
    // A namespace `var` stays in the namespace.
    let source = r#"namespace N { var v = "x"; } const r = <p>{v}</p>;"#;
    assert_eq!(
        visible(source, CollectAt::StatementEnd)[0].1,
        Visible::Unbound(None)
    );
}

#[test]
fn only_what_static_evaluation_reaches_is_recorded() {
    // A nested root's own values are recorded; a function's body and a call's arguments are
    // not evaluated.
    let source = r#"const a = "x"; const r = <A render={() => <p>{a}</p>} b={a} c={f(a)} />;"#;
    let names: Vec<_> = visible(source, CollectAt::StatementEnd)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["a", "a"]);
}

#[test]
fn nested_roots_see_the_bindings_of_their_source_position() {
    let source =
        r#"const a = "x"; function f(p) { return <A render={(n) => <p>{a}{n}{p}</p>} />; }"#;
    let found = visible(source, CollectAt::StatementEnd);
    assert_eq!(found[0].1.value(), text("x").as_ref());
    assert!(matches!(found[1].1, Visible::Binding(_)));
    assert!(matches!(found[2].1, Visible::Binding(_)));
}

#[test]
fn a_nested_root_reads_a_later_constant_folded() {
    let b = |source: &str| {
        visible(source, CollectAt::StatementEnd)
            .into_iter()
            .find(|(name, _)| name == "b")
            .map(|(_, visible)| visible)
            .unwrap()
    };
    // Declared later in the same function: read folded, not in its temporal dead zone.
    let source = r#"function f() { const r = <p>{x && <i>{b}</i>}</p>; const b = "y"; return r; }"#;
    assert_eq!(b(source).value(), text("y").as_ref());
    // Declared later at module level.
    let source = r#"function f() { return <p>{x && <i>{b}</i>}</p>; } const b = "y";"#;
    assert_eq!(b(source).value(), text("y").as_ref());
    // Reassigned, or not a constant: not folded.
    let source = r#"function f() { const r = <p>{x && <i>{b}</i>}</p>; let b = "y"; return r; }"#;
    assert_eq!(b(source).value(), None);
}
