//! The napi `transform` options on the legacy compiler: the defaults and error order
//! `legacy.rs` resolves before legacy compiles. They live here rather than in the host's
//! `tests/` because a host test binary that reaches the napi types does not link: napi's `noop`
//! stubs leave symbols undefined there.

use solidjs_compiler::TransformOptions;
use solidjs_compiler::legacy::transform;

#[test]
fn omitted_options_match_babel_plugin_defaults() {
    let result = transform(
        "const view = <For each={list}>{item => item}</For>;".into(),
        None,
    )
    .expect("Solid apps can omit moduleName and builtIns");
    assert!(
        result.code.contains("@solidjs/web"),
        "default moduleName: {}",
        result.code
    );
    assert!(
        result.code.contains("For as _$For"),
        "default builtIns auto-import For: {}",
        result.code
    );
}

#[test]
fn explicit_empty_built_ins_does_not_auto_import() {
    let result = transform(
        "const view = <For each={list}>{item => item}</For>;".into(),
        Some(TransformOptions {
            built_ins: Some(Vec::new()),
            ..TransformOptions::default()
        }),
    )
    .expect("empty builtIns is an explicit opt-out");
    assert!(
        !result.code.contains("For as _$For"),
        "empty builtIns should leave For as a user component: {}",
        result.code
    );
}

#[test]
fn require_import_source_skip_does_not_need_module_name() {
    let source = "const view = <div />;".to_string();
    let result = transform(
        source.clone(),
        Some(TransformOptions {
            require_import_source: Some("expected-library".into()),
            ..TransformOptions::default()
        }),
    )
    .expect("a skipped file does not require a module name");

    assert_eq!(result.code, source);

    let matching = "/** @jsxImportSource expected-library */\nconst view = <div />;";
    let result = transform(
        matching.into(),
        Some(TransformOptions {
            require_import_source: Some("expected-library".into()),
            ..TransformOptions::default()
        }),
    )
    .expect("a matching file compiles with default moduleName");
    assert!(result.code.contains("@solidjs/web"));
}

#[test]
fn legacy_validation_order_is_preserved() {
    let skipped = "const view = <div />;".to_string();
    let result = transform(
        skipped.clone(),
        Some(TransformOptions {
            generate: Some("invalid".into()),
            require_import_source: Some("expected-library".into()),
            ..TransformOptions::default()
        }),
    )
    .expect("requireImportSource skip precedes generate validation");
    assert_eq!(result.code, skipped);

    let result = transform(
        "const view = <div>".into(),
        Some(TransformOptions {
            module_name: Some("dom".into()),
            generate: Some("invalid".into()),
            ..TransformOptions::default()
        }),
    );
    let Err(error) = result else {
        panic!("invalid syntax should fail before generate validation");
    };
    assert!(!error.to_string().contains("implements DOM"));

    let result = transform(
        "const view = <div />;".into(),
        Some(TransformOptions {
            generate: Some("invalid".into()),
            ..TransformOptions::default()
        }),
    );
    let Err(error) = result else {
        panic!("an unsupported generate mode is an error");
    };
    assert!(error.to_string().contains("implements DOM"));
}

#[test]
fn explicit_empty_module_name_remains_accepted() {
    transform(
        "const view = <div />;".into(),
        Some(TransformOptions {
            module_name: Some(String::new()),
            ..TransformOptions::default()
        }),
    )
    .expect("next accepts an explicitly empty moduleName");
}
