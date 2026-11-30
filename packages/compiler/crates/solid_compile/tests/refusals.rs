//! What used to fall back to legacy and now compiles, or is a compile error: the paths no
//! `solid-diff` task reaches (simplification batch 6).

use solid_compile::{Generate, Passes, SsrOptions, TransformOptions, Transformed, Unsupported};

fn options<'o>(generate: Generate<'o>, tsrx: bool, passes: Passes<'o>) -> TransformOptions<'o> {
    TransformOptions {
        filename: Some(if tsrx { "input.tsrx" } else { "input.tsx" }),
        require_import_source: None,
        tsrx,
        source_map: false,
        static_marker: "@static",
        built_ins: &[],
        lower_show: false,
        generate,
        passes,
    }
}

fn ssr(memo_wrapper: Option<&str>) -> Generate<'_> {
    Generate::Ssr(SsrOptions {
        module_name: "@solidjs/web",
        hydratable: false,
        validate: true,
        wrap_conditionals: true,
        memo_wrapper,
        component_names: false,
        location_base: None,
        hoist_props: false,
        dev: false,
    })
}

/// Simplification step 15: without a memo helper, the getter of one child Babel wraps (more
/// children survive its `filterChildren`) returns the child as written. Legacy took the body of
/// the call's function argument (`return b;`).
#[test]
fn ssr_one_wrapped_child_without_a_memo_is_returned_as_written() {
    let source = "export const a = <C> \n  {foo(() => b)}</C>;";
    let code = match solid_compile::transform(source, &options(ssr(None), false, Passes::default()))
    {
        Ok(Transformed::Output(output)) => output.code,
        Ok(Transformed::Unsupported(unsupported)) => panic!("refused: {unsupported:?}"),
        Err(error) => panic!("error: {}", error.message),
    };
    assert!(code.contains("return foo(() => b);"), "{code}");
}

/// JSX in an `<option>`'s value, `selected` or text that the server reads again to mark the
/// option is the compile error `solid/option-value-jsx`; under a `<select>` without a value
/// (read once) it compiles.
#[test]
fn ssr_option_value_jsx_is_a_compile_error() {
    for source in [
        "export const a = <select value={v}><option value={<b />}>x</option></select>;",
        "export const a = <option selected={<b />} />;",
        "export const a = <option>{x ? <b /> : \"y\"}</option>;",
    ] {
        match solid_compile::transform(
            source,
            &options(ssr(Some("memo")), false, Passes::default()),
        ) {
            Err(error) => {
                assert_eq!(error.code, solid_plan::OPTION_VALUE_JSX, "{source}");
                assert_eq!(error.code, "solid/option-value-jsx");
                assert!(
                    error.message.starts_with("An <option>'s value"),
                    "{}",
                    error.message
                );
            }
            Ok(_) => panic!("compiled: {source}"),
        }
    }
    let unbound = "export const a = <select><option value={<b />}>x</option></select>;";
    assert!(matches!(
        solid_compile::transform(
            unbound,
            &options(ssr(Some("memo")), false, Passes::default())
        ),
        Ok(Transformed::Output(_))
    ));
}

/// `passes` on a TSRX module is a configuration error (lazy and refresh do not read TSRX).
#[test]
fn passes_on_tsrx_are_a_configuration_error() {
    let passes = Passes {
        lazy: true,
        refresh: None,
    };
    match solid_compile::transform(
        "export const a = 1;",
        &options(ssr(Some("memo")), true, passes),
    ) {
        Err(error) => {
            assert_eq!(error.code, "solid/configuration");
            assert_eq!(error.message, "`passes` do not apply to TSRX sources");
        }
        Ok(_) => panic!("compiled"),
    }
}

/// A broken invariant is the one internal compile error, never a fallback.
#[test]
fn a_broken_invariant_is_an_internal_error() {
    let error = Unsupported::internal(Default::default(), "an invariant")
        .internal_error()
        .expect("an internal error");
    assert_eq!(error.code, solid_plan::INTERNAL);
    assert_eq!(error.code, "solid/internal");
    assert!(
        error
            .message
            .starts_with("Internal compiler error (an invariant).")
    );
    assert!(
        Unsupported::new(Default::default(), "not ported")
            .internal_error()
            .is_none()
    );
}

/// A build without the `tsrx` feature reports TSRX sources as a configuration error, in legacy's
/// words.
#[cfg(not(feature = "tsrx"))]
#[test]
fn tsrx_without_the_feature_is_a_configuration_error() {
    let source = "export const a = 1;";
    match solid_compile::transform(source, &options(ssr(Some("memo")), true, Passes::default())) {
        Err(error) => {
            assert_eq!(error.code, "solid/configuration");
            assert!(
                error.message.contains("the `tsrx` feature"),
                "{}",
                error.message
            );
        }
        Ok(_) => panic!("compiled"),
    }
}
