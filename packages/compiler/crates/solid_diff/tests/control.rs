//! Controls: a snapshot names every moved field, and every export is exercised on real inputs
//! (not only probes); what the compiler makes of its probes.

use solid_diff::{Compiler, Input, InputKind, Outcome, Task, all_tasks, snapshot};

/// The compiler with one planted change.
struct Mutant(fn(&Task, &mut Outcome));

impl Compiler for Mutant {
    fn name(&self) -> &'static str {
        "mutant"
    }

    fn run(&self, task: &Task, input: &Input) -> Outcome {
        let mut outcome = solid_diff::Rebuilt.run(task, input);
        (self.0)(task, &mut outcome);
        outcome
    }
}

fn inputs() -> Vec<Input> {
    vec![Input {
        path: "control/app.tsx".into(),
        filename: "app.tsx".into(),
        source: r#"
                "use server";
                import { lazy } from "solid-js";
                const Page = lazy(() => import("./page"));
                export async function save(x: number) { "use server"; return x; }
                export default function App(props: { n: number }) {
                  return <div class={props.n > 1 ? "a" : "b"} onClick={() => save(1)}><Page />{props.n}</div>;
                }
            "#
        .into(),
        kind: InputKind::Jsx,
    }]
}

/// The (task, field) pairs a snapshot of the mutant moves against one of the compiler.
fn moved(mutant: Mutant) -> Vec<(String, &'static str)> {
    let before = snapshot::record(&solid_diff::Rebuilt, &inputs(), &all_tasks(), 1);
    let after = snapshot::record(&mutant, &inputs(), &all_tasks(), 1);
    snapshot::compare(&before, &after)
        .into_iter()
        .flat_map(|moved| {
            moved
                .fields
                .into_iter()
                .map(move |field| (moved.task.clone(), field))
        })
        .collect()
}

#[test]
fn a_snapshot_of_the_same_compiler_does_not_move() {
    let before = snapshot::record(&solid_diff::Rebuilt, &inputs(), &all_tasks(), 2);
    assert!(
        before.lines().count() > 40,
        "too few outcomes: {}",
        before.lines().count()
    );
    let after = snapshot::record(&solid_diff::Rebuilt, &inputs(), &all_tasks(), 1);
    assert!(snapshot::compare(&before, &after).is_empty());
}

#[test]
fn a_code_change_in_one_task_moves_that_task_only() {
    let found = moved(Mutant(|task, out| {
        if task.name == "jsx/ssr" {
            out.code.push(' ');
        }
    }));
    assert_eq!(found, vec![("jsx/ssr".to_owned(), "code")]);
}

#[test]
fn every_field_is_hashed() {
    let found = moved(Mutant(|task, out| match task.name.as_str() {
        "jsx/dom/source-map" => out.map = Some("{}".into()),
        "lazy" => out.css = Some("x".into()),
        "refresh/vite" => out.css_hash = Some("x".into()),
        "server-fn/server" => out.meta = Some("valid=false".into()),
        "jsx/dom" => out.error = Some("boom".into()),
        _ => {}
    }));
    let fields: Vec<_> = found.iter().map(|(_, field)| *field).collect();
    for field in ["map", "css", "css_hash", "meta", "error"] {
        assert!(fields.contains(&field), "{field} not hashed: {found:?}");
    }
}

#[test]
fn every_task_applies_to_some_input() {
    let inputs = solid_diff::inputs::discover();
    for task in all_tasks() {
        assert!(
            inputs.iter().any(|input| task.applies_to(input)),
            "{} applies to no input",
            task.name
        );
    }
}

/// The `lazy` export is exercised: it rewrites real inputs.
#[test]
fn lazy_rewrites_real_inputs() {
    let inputs = solid_diff::inputs::discover();
    let task = all_tasks().into_iter().find(|t| t.name == "lazy").unwrap();
    let rewritten: Vec<_> = inputs
        .iter()
        .filter(|input| task.applies_to(input))
        .filter(|input| solid_diff::Rebuilt.run(&task, input).code != input.source)
        .collect();
    assert!(
        rewritten.len() >= 15,
        "only {} inputs rewritten",
        rewritten.len()
    );
}

/// The `refresh` export is exercised: under every option variant it rewrites real inputs
/// (registrations, render fixes, reloads).
#[test]
fn refresh_rewrites_real_inputs() {
    let inputs = solid_diff::inputs::discover();
    for task in all_tasks()
        .into_iter()
        .filter(|t| t.name.starts_with("refresh/"))
    {
        let mut rewritten = 0;
        let mut errors = 0;
        for input in inputs.iter().filter(|input| task.applies_to(input)) {
            let rebuilt = solid_diff::Rebuilt.run(&task, input);
            if rebuilt.error.is_some() {
                errors += 1;
            } else if rebuilt.code != input.source {
                rewritten += 1;
            }
        }
        // `esm` and `webpack5` are not bundlers the pass knows: every input is the same error.
        if matches!(task.name.as_str(), "refresh/esm" | "refresh/webpack5") {
            assert_eq!(rewritten, 0, "{}", task.name);
            assert!(errors > 1_000, "{}: only {errors} errors", task.name);
        } else {
            assert!(
                rewritten >= 1_000,
                "{}: only {rewritten} inputs rewritten",
                task.name
            );
        }
    }
}

/// The `source-names` export is exercised: in every option set it rewrites real inputs and the
/// probes.
#[test]
fn source_names_rewrites_real_inputs() {
    let inputs = solid_diff::inputs::discover();
    for task in all_tasks()
        .into_iter()
        .filter(|t| t.name.starts_with("source-names"))
    {
        let rewritten: Vec<_> = inputs
            .iter()
            .filter(|input| task.applies_to(input))
            .filter(|input| solid_diff::Rebuilt.run(&task, input).code != input.source)
            .collect();
        assert!(
            rewritten.len() >= 1_000,
            "{}: only {} inputs rewritten",
            task.name,
            rewritten.len()
        );
        for probe in ["source-names-primitives.ts", "source-names-prefixes.tsx"] {
            assert!(
                rewritten.iter().any(|input| input.filename == probe),
                "{}: {probe} not rewritten",
                task.name
            );
        }
    }
}

/// `transformDirectives` is exercised: in every option set it extracts functions from many
/// inputs (fixtures, probes, corpus), and the client build's dead-code removal takes code out of
/// the probes written for it.
#[test]
fn directives_extract_functions_from_real_inputs() {
    let inputs = solid_diff::inputs::discover();
    for task in all_tasks()
        .into_iter()
        .filter(|t| t.name.starts_with("server-fn/"))
    {
        let mut extracted = 0;
        let mut rejected = 0;
        for input in inputs.iter().filter(|input| task.applies_to(input)) {
            let rebuilt = solid_diff::Rebuilt.run(&task, input);
            if rebuilt.error.is_some() {
                rejected += 1;
            } else if rebuilt
                .meta
                .as_deref()
                .is_some_and(|meta| meta.contains('|'))
            {
                extracted += 1;
            }
        }
        eprintln!("{}: {extracted} extracted, {rejected} rejected", task.name);
        assert!(
            extracted >= 80,
            "{}: only {extracted} inputs extract",
            task.name
        );
        assert!(
            rejected >= 25,
            "{}: only {rejected} inputs rejected",
            task.name
        );
    }

    let client = all_tasks()
        .into_iter()
        .find(|t| t.name == "server-fn/client")
        .unwrap();
    let probe = |name: &str| {
        let input = inputs.iter().find(|input| input.filename == name).unwrap();
        solid_diff::Rebuilt.run(&client, input).code
    };
    let removed = probe("server-fn-dce.ts");
    for gone in [
        "defaultSecret",
        "class Helper",
        "helperFunction",
        "restObject",
        "OnlyType",
        "./mixed",
    ] {
        assert!(!removed.contains(gone), "{gone} survived:\n{removed}");
    }
    assert_eq!(probe("server-fn-dce-self.ts").trim(), "");
    assert!(probe("server-fn-eval.ts").contains("./server-only"));
}

/// A custom directive (`directive: "use action"`) behaves as the default one does: every
/// directives probe and fixture rewritten to use it compiles to the output the default directive
/// gives the original, with the directive text replaced.
#[test]
fn directives_honor_a_custom_directive() {
    let inputs: Vec<_> = solid_diff::inputs::discover()
        .into_iter()
        .filter(|input| {
            input.filename.starts_with("server-fn-")
                || input.path.to_string_lossy().contains("directives")
        })
        .filter(|input| input.mentions("use server"))
        // A directive spelled with an escape (`"use\x20server"`) is not rewritten.
        .filter(|input| !input.source.contains("use\\"))
        .collect();
    assert!(inputs.len() >= 60, "only {} inputs", inputs.len());
    let mut extracted = 0;
    for input in &inputs {
        let source = input.source.replace("use server", "use action");
        for (mode, env) in [
            ("server", None),
            ("client", None),
            ("client", Some("development")),
        ] {
            let options = |directive: Option<&str>| solidjs_compiler::TransformDirectivesOptions {
                filename: Some(input.filename.clone()),
                root: Some("/".into()),
                mode: Some(mode.into()),
                env: env.map(Into::into),
                directive: directive.map(Into::into),
                ..Default::default()
            };
            let summary = |result: napi::Result<solidjs_compiler::TransformDirectivesResult>| {
                result
                    .map(|out| {
                        let functions: Vec<_> = out
                            .functions
                            .iter()
                            .map(|f| format!("{}|{}|{}", f.id, f.name, f.exports.join(",")))
                            .collect();
                        (
                            out.code.replace("use server", "use action"),
                            out.valid,
                            functions,
                        )
                    })
                    .map_err(|error| error.reason.replace("use server", "use action"))
            };
            let default = summary(solidjs_compiler::transform_directives(
                input.source.clone(),
                Some(options(None)),
            ));
            let custom = summary(solidjs_compiler::transform_directives(
                source.clone(),
                Some(options(Some("use action"))),
            ));
            if default
                .as_ref()
                .is_ok_and(|(_, _, functions)| !functions.is_empty())
            {
                extracted += 1;
            }
            assert_eq!(custom, default, "{mode}: {}", input.path.display());
        }
    }
    assert!(extracted >= 100, "only {extracted} runs extract");
}

/// `transform` is exercised: under every DOM option variant it compiles real inputs (not just
/// probes) with templates and with component calls.
#[test]
fn transform_compiles_real_inputs() {
    use solid_diff::{Coverage, rebuild_coverage};
    let inputs = solid_diff::inputs::discover();
    let tasks: Vec<_> = all_tasks()
        .into_iter()
        .filter(|t| t.name == "jsx/dom" || t.name.starts_with("jsx/dom/"))
        .collect();
    // One thread per task: the debug build is slow over every input.
    std::thread::scope(|scope| {
        for task in &tasks {
            let inputs = &inputs;
            scope.spawn(move || {
                let mut templates = 0;
                let mut components = 0;
                for input in inputs.iter().filter(|input| task.applies_to(input)) {
                    let coverage = rebuild_coverage(task, input).expect("a transform task");
                    let probe = input.path.components().any(|c| c.as_os_str() == "probes");
                    if coverage == Coverage::Templates && !probe {
                        templates += 1;
                    }
                    if coverage == Coverage::Components && !probe {
                        components += 1;
                    }
                }
                if task.name == "jsx/dom/require-import-source" {
                    // No real input opts in with `@jsxImportSource solid-js`: each is returned
                    // as written.
                    assert_eq!(templates + components, 0, "{}", task.name);
                } else {
                    assert!(
                        components >= 1_250,
                        "{}: only {components} real inputs compiled with components only",
                        task.name
                    );
                    assert!(
                        templates >= 1_600,
                        "{}: only {templates} real inputs compiled with templates",
                        task.name
                    );
                }
            });
        }
    });
}

/// What the DOM `transform` makes of its probes: templates, component calls, or a compile error.
#[test]
fn dom_transform_probes() {
    use solid_diff::{Coverage, rebuild_coverage};
    let inputs = solid_diff::inputs::discover();
    let task = all_tasks()
        .into_iter()
        .find(|t| t.name == "jsx/dom")
        .unwrap();
    let coverage = |name: &str| {
        let input = inputs
            .iter()
            .find(|input| input.path.ends_with(format!("probes/{name}")))
            .unwrap_or_else(|| panic!("probe {name}"));
        rebuild_coverage(&task, input).unwrap()
    };
    for probe in [
        "dom-static-attributes.tsx",
        "dom-static-closing.tsx",
        "dom-static-dedup.tsx",
        "dom-static-names.tsx",
        "dom-static-sites.tsx",
        "dom-static-text.tsx",
        "dom-static-values.tsx",
        "dom-static-walk-ids.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
    // The validate error is the rebuild's own.
    assert_eq!(coverage("dom-static-invalid.tsx"), Coverage::NoTemplates);
    assert_eq!(
        coverage("dom-nested-ref-assignable.tsx"),
        Coverage::Templates
    );
    // JSX in the left of a memoized `&&` keeps the `&&` as written (read once).
    assert_eq!(coverage("dom-static-mixed.tsx"), Coverage::Templates);
    // A reassigned name never folds: it is inserted as a hole.
    assert_eq!(coverage("dom-holes-reassigned.tsx"), Coverage::Templates);
    for probe in [
        "dom-holes-markers.tsx",
        "dom-holes-values.tsx",
        "dom-holes-conditions.tsx",
        "dom-nested-references.tsx",
        "dom-attrs-runtime.tsx",
        "dom-attrs-events.tsx",
        "dom-attrs-refs.tsx",
        "dom-attrs-objects.tsx",
        "dom-attrs-named-runtime.tsx",
        "dom-attrs-object-nested-fold.tsx",
        "dom-attrs-spreads.tsx",
        "dom-this.tsx",
        "dom-this-ref.tsx",
        "dom-this-ref-forms.tsx",
        "dom-small-forms.tsx",
        "dom-components-children.tsx",
        "dom-components-in-elements.tsx",
        "dom-fragments.tsx",
        "dom-nested-phases.tsx",
        "dom-nested-getters.tsx",
        "dom-nested-holes.tsx",
        "dom-nested-attrs.tsx",
        "dom-nested-functions.tsx",
        "dom-nested-bindings.tsx",
        "dom-nested-ref.tsx",
        "dom-nested-dropped.tsx",
        "dom-nested-class-fields.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
    for probe in [
        "dom-components-callees.tsx",
        "dom-components-props.tsx",
        "dom-components-spreads.tsx",
        "dom-components-refs.tsx",
        "dom-components-sites.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Components, "{probe}");
    }
    // A fragment child of a native element is a compile error.
    assert_eq!(
        coverage("dom-fragments-child-error.tsx"),
        Coverage::NoTemplates
    );
    // An import or export outside the module top is a compile error.
    for probe in [
        "dom-labeled-import.tsx",
        "ssr-export-in-function.tsx",
        "ssr-import-in-function-hoist-props.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::NoTemplates, "{probe}");
    }
    // A component ref that is an optional chain other than `a?.b` is a compile error.
    for probe in [
        "dom-error-ref-optional-call.tsx",
        "dom-error-ref-optional-computed.tsx",
        "dom-error-ref-optional-deep.tsx",
        "dom-error-ref-optional-nested.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::NoTemplates, "{probe}");
    }
    assert_eq!(coverage("dom-ref-optional-kept.tsx"), Coverage::Templates);
    // An object attribute that is not split, and an object handler, are values as written.
    for probe in [
        "dom-attrs-object-jsx.tsx",
        "dom-attrs-object-handler-fold.tsx",
        "dom-attrs-object-method.tsx",
        "dom-attrs-object-getter.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
    // A coverage pragma leads the children getter it guards.
    assert_eq!(coverage("dom-components-pragma.tsx"), Coverage::Components);
    // A string `fallback` keeps the component.
    assert_eq!(coverage("dom-components-show.tsx"), Coverage::Components);
    // `<Show>` lowered to its ternary, a callback child to its body.
    for probe in [
        "dom-show-forms.tsx",
        "dom-show-nested.tsx",
        "dom-show-callbacks.tsx",
        // A `when` reading bindings that fold to nothing; `u()` as a component prop's value.
        "dom-show-callback-identifier.tsx",
        "dom-show-callback-inert-when.tsx",
        "dom-show-callback-prop-call.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
    // A callback whose `when` is not a plain read keeps the component (its body a template).
    assert_eq!(coverage("dom-show-callback.tsx"), Coverage::Templates);
    // A callback the lowering would read differently keeps the component; a static `when` is
    // lowered.
    for probe in [
        "dom-show-callback-bare.tsx",
        "dom-show-callback-static.tsx",
        "dom-show-callback-marked.tsx",
        "dom-show-callback-shape.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
    // C5a-d: JSX in a declaration pattern, a class property key, decorator or arrow parameters,
    // and a class inside a root compile.
    for probe in [
        "dom-nested-class.tsx",
        "dom-class-inside-root.tsx",
        "dom-declaration-pattern-jsx.tsx",
        "dom-class-property-key-jsx.tsx",
        "dom-class-arrow-param-jsx.tsx",
        "dom-this-parameter-default.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
    // Batch 5: with roots laid out in source order, a function in a computed method key is a
    // function like any other.
    assert_eq!(coverage("dom-this-computed-key.tsx"), Coverage::Templates);
    for probe in [
        "dom-static-fallback-split.tsx",
        "dom-static-fallback-namespace.tsx",
        "dom-nested-late-binding.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
}

/// Nested roots are exercised: real inputs whose roots hold roots in their expressions compile.
#[test]
fn transform_compiles_real_nested_roots() {
    use solid_diff::{Coverage, rebuild_coverage};
    use solid_semantic::{Needs, Options};
    let inputs = solid_diff::inputs::discover();
    let task = all_tasks()
        .into_iter()
        .find(|t| t.name == "jsx/dom")
        .unwrap();
    let built_ins = solid_compile::default_built_ins();
    let options = solid_plan::PlanOptions {
        wrap_conditionals: true,
        built_ins: &built_ins,
        lower_show: Some("@solidjs/web"),
        universal: false,
        memo_wrapper: true,
        dom_elements: None,
    };
    let mut nested = 0;
    for input in inputs.iter().filter(|input| task.applies_to(input)) {
        let probe = input.path.components().any(|c| c.as_os_str() == "probes");
        // TSRX goes through its frontend, not `solid_syntax::parse`.
        if probe
            || input.kind == InputKind::Tsrx
            || !matches!(
                rebuild_coverage(&task, input),
                Some(Coverage::Templates | Coverage::Components)
            )
        {
            continue;
        }
        let allocator = oxc_allocator::Allocator::default();
        let document = solid_kernel::Document::new(&input.source, &input.filename);
        let mut module = solid_syntax::parse(&allocator, &document).expect("it compiled");
        solid_syntax::normalize_jsx_attribute_values(&allocator, &mut module.program);
        let facts = solid_semantic::analyze(
            &module,
            Needs::JSX | Needs::STATIC_VALUES | Needs::BUILTIN_SHADOWING | Needs::SHOW,
            &Options {
                built_ins: &solid_compile::DEFAULT_BUILT_INS,
                lower_show: Some("@solidjs/web"),
                ..Options::default()
            },
        );
        let plans = solid_plan::build(&module, &facts, &options).expect("it compiled");
        if plans.roots.values().any(|root| root.parent.is_some()) {
            nested += 1;
        }
    }
    eprintln!("compiled with nested roots: {nested}");
    assert!(
        nested >= 700,
        "only {nested} real inputs compiled with nested roots"
    );
}

/// The SSR `transform` is exercised: under every SSR option variant it compiles real inputs with
/// templates and with component calls only.
#[test]
fn ssr_transform_compiles_real_inputs() {
    use solid_diff::{Coverage, rebuild_coverage};
    let inputs = solid_diff::inputs::discover();
    let tasks: Vec<_> = all_tasks()
        .into_iter()
        .filter(|t| t.name.starts_with("jsx/ssr"))
        .collect();
    assert_eq!(tasks.len(), 10);
    std::thread::scope(|scope| {
        for task in &tasks {
            let inputs = &inputs;
            scope.spawn(move || {
                let mut templates = 0;
                let mut components = 0;
                for input in inputs.iter().filter(|input| task.applies_to(input)) {
                    let coverage = rebuild_coverage(task, input).expect("a transform task");
                    let probe = input.path.components().any(|c| c.as_os_str() == "probes");
                    if coverage == Coverage::Templates && !probe {
                        templates += 1;
                    }
                    if coverage == Coverage::Components && !probe {
                        components += 1;
                    }
                }
                eprintln!(
                    "{}: {templates} real inputs with templates, {components} with components only",
                    task.name
                );
                let (template_floor, component_floor) = (1_950, 1_450);
                assert!(
                    templates >= template_floor,
                    "{}: only {templates} real inputs compiled with templates",
                    task.name
                );
                assert!(
                    components >= component_floor,
                    "{}: only {components} real inputs compiled with components only",
                    task.name
                );
            });
        }
    });
}

/// What the SSR `transform` makes of its probes.
#[test]
fn ssr_transform_probes() {
    use solid_diff::{Coverage, rebuild_coverage};
    let inputs = solid_diff::inputs::discover();
    let task = all_tasks()
        .into_iter()
        .find(|t| t.name == "jsx/ssr")
        .unwrap();
    let coverage = |name: &str| {
        let input = inputs
            .iter()
            .find(|input| input.path.ends_with(format!("probes/{name}")))
            .unwrap_or_else(|| panic!("probe {name}"));
        rebuild_coverage(&task, input).unwrap()
    };
    for probe in [
        "ssr-static-attributes.tsx",
        "ssr-static-text.tsx",
        "ssr-static-links.tsx",
        "ssr-holes-escape.tsx",
        "ssr-holes-scopes.tsx",
        "ssr-holes-statements.tsx",
        "ssr-attrs-runtime.tsx",
        "ssr-attrs-objects.tsx",
        "dom-static-sites.tsx",
        "dom-static-dedup.tsx",
        "dom-static-unicode.tsx",
        // The fold DOM refuses: SSR learns `a` before its statement.
        "dom-static-fallback-split.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
    // The compile errors are the rebuild's own.
    for probe in [
        "ssr-static-invalid.tsx",
        "ssr-static-invalid-svg.tsx",
        "dom-static-invalid.tsx",
        "dom-fragments-child-error.tsx",
        "dom-removed-before-fragment.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::NoTemplates, "{probe}");
    }
    assert_eq!(coverage("ssr-static-link-claim.tsx"), Coverage::Templates);
    assert_eq!(coverage("ssr-spreads.tsx"), Coverage::Templates);
    assert_eq!(coverage("ssr-child-properties.tsx"), Coverage::Templates);
    assert_eq!(coverage("ssr-textarea.tsx"), Coverage::Templates);
    assert_eq!(coverage("ssr-selects.tsx"), Coverage::Templates);
    // Hydratable output compiles too.
    let hydratable = all_tasks()
        .into_iter()
        .find(|t| t.name == "jsx/ssr-hydratable")
        .unwrap();
    for probe in [
        "ssr-hydratable.tsx",
        "ssr-hoist-props.tsx",
        "ssr-static-link-claim.tsx",
        "ssr-spreads.tsx",
        "ssr-child-properties.tsx",
        "ssr-textarea.tsx",
        "ssr-selects.tsx",
    ] {
        let input = inputs
            .iter()
            .find(|input| input.path.ends_with(format!("probes/{probe}")))
            .unwrap();
        assert_eq!(
            rebuild_coverage(&hydratable, input).unwrap(),
            Coverage::Templates,
            "{probe}"
        );
    }
    // A statement root's temps are one `var` before its statement, whatever function bodies
    // the statement holds (simplification step 16).
    for probe in [
        "ssr-holes-stolen-setup.tsx",
        "ssr-holes-stolen-setup-value.tsx",
        "ssr-holes-beside.tsx",
        "ssr-components-statements.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
    assert_eq!(coverage("ssr-fragments.tsx"), Coverage::Templates);
    // Props getters compile with `hoistProps` and without it.
    let hoist_off = all_tasks()
        .into_iter()
        .find(|t| t.name == "jsx/ssr/hoist-props-off")
        .unwrap();
    assert_eq!(coverage("ssr-nested-plain.tsx"), Coverage::Templates);
    assert_eq!(coverage("ssr-nested-places.tsx"), Coverage::Templates);
    for (probe, compiled) in [
        ("ssr-components-props.tsx", Coverage::Components),
        ("ssr-components-children.tsx", Coverage::Templates),
        ("ssr-components-in-elements.tsx", Coverage::Templates),
        ("ssr-nested-holes.tsx", Coverage::Templates),
        ("ssr-nested-components.tsx", Coverage::Templates),
        ("ssr-nested-show.tsx", Coverage::Templates),
        ("ssr-nested-this.tsx", Coverage::Templates),
        ("ssr-hoist-props.tsx", Coverage::Templates),
    ] {
        assert_eq!(coverage(probe), compiled, "{probe}");
        let input = inputs
            .iter()
            .find(|input| input.path.ends_with(format!("probes/{probe}")))
            .unwrap();
        assert_eq!(
            rebuild_coverage(&hoist_off, input).unwrap(),
            compiled,
            "{probe}"
        );
    }
    // A generated `Array.isArray` or `undefined` is never a capture (simplification step 10).
    for probe in [
        "ssr-hoist-props-array.tsx",
        "ssr-hoist-props-shadowed-undefined.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Components, "{probe}");
    }
    let input = inputs
        .iter()
        .find(|input| input.path.ends_with("probes/ssr-nested-stolen-setup.tsx"))
        .unwrap();
    assert_eq!(
        rebuild_coverage(&hoist_off, input).unwrap(),
        Coverage::Templates
    );
}

/// The universal `transform` is exercised: under every universal option variant it compiles
/// real inputs with `createElement` calls.
#[test]
fn universal_transform_compiles_real_inputs() {
    use solid_diff::{Coverage, rebuild_coverage};
    let inputs = solid_diff::inputs::discover();
    let tasks: Vec<_> = all_tasks()
        .into_iter()
        .filter(|t| t.name.starts_with("jsx/universal"))
        .collect();
    assert_eq!(tasks.len(), 10);
    std::thread::scope(|scope| {
        for task in &tasks {
            let inputs = &inputs;
            scope.spawn(move || {
                let mut elements = 0;
                for input in inputs.iter().filter(|input| task.applies_to(input)) {
                    let coverage = rebuild_coverage(task, input).expect("a transform task");
                    let probe = input.path.components().any(|c| c.as_os_str() == "probes");
                    if coverage == Coverage::Templates && !probe {
                        elements += 1;
                    }
                }
                eprintln!("{}: {elements} real inputs with elements", task.name);
                assert!(
                    elements >= 700,
                    "{}: only {elements} real inputs compiled with elements",
                    task.name
                );
            });
        }
    });
}

/// What the universal `transform` makes of its probes.
#[test]
fn universal_transform_probes() {
    use solid_diff::{Coverage, rebuild_coverage};
    let inputs = solid_diff::inputs::discover();
    let task = all_tasks()
        .into_iter()
        .find(|t| t.name == "jsx/universal")
        .unwrap();
    let coverage = |name: &str| {
        let input = inputs
            .iter()
            .find(|input| input.path.ends_with(format!("probes/{name}")))
            .unwrap_or_else(|| panic!("probe {name}"));
        rebuild_coverage(&task, input).unwrap()
    };
    for probe in [
        "universal-text.tsx",
        "universal-class-fields.tsx",
        "universal-attrs.tsx",
        "universal-effects.tsx",
        "universal-refs.tsx",
        "universal-spreads.tsx",
        "universal-nested-deferred.tsx",
        "universal-nested-inline.tsx",
        "universal-nested.tsx",
        "universal-conditions-fragments.tsx",
        "universal-conditions-show.tsx",
        "universal-options.tsx",
        "universal-show.tsx",
        "universal-this.tsx",
        "universal-this-tags.tsx",
        "universal-children-attribute.tsx",
        "universal-declarators.tsx",
        "universal-conditions-deep.tsx",
        "universal-conditions-deep-cases.tsx",
        // A fragment deeper inside a condition branch under an object: a value of its own.
        "universal-conditions-deep-object.tsx",
        "universal-condition-branch-fragment-value.tsx",
    ] {
        assert_eq!(coverage(probe), Coverage::Templates, "{probe}");
    }
}

/// Every kind of compile error is reached by some probe: parse errors, removed 1.x attributes,
/// the validator, fragment children, the passes' option checks, the server-function rules, and
/// the compiler's own codes. (Each error's text is in the snapshot's `error` field.)
#[test]
fn every_error_kind_is_reached() {
    let inputs: Vec<_> = solid_diff::inputs::discover()
        .into_iter()
        .filter(|input| input.path.components().any(|c| c.as_os_str() == "probes"))
        .collect();
    let tasks: Vec<_> = all_tasks()
        .into_iter()
        .filter(|task| {
            matches!(
                task.name.as_str(),
                "jsx/dom"
                    | "jsx/ssr"
                    | "jsx/dom/source-map"
                    | "jsx/dom-hydratable"
                    | "lazy"
                    | "refresh/vite"
                    | "refresh/esm"
                    | "server-fn/server"
                    | "source-names"
                    | "vite/ssr"
            ) || task.name.starts_with("config/")
        })
        .collect();
    let mut errors = Vec::new();
    for input in &inputs {
        for task in tasks.iter().filter(|task| task.applies_to(input)) {
            errors.extend(solid_diff::Rebuilt.run(task, input).error);
        }
    }
    for kind in [
        "was removed in Solid",
        "namespace, which was removed in Solid",
        "The HTML provided is malformed",
        "Fragments can only be used top level in JSX",
        "Fragments and spread children are not implemented yet",
        "Expected corresponding JSX closing tag",
        "Unterminated string",
        "Identifiers in JSX cannot contain hyphens",
        "Missing initializer in const declaration",
        "Unexpected token",
        "option must be \"vite\" or \"standard\"",
        "transformRefresh does not support",
        "transformDirectives requires a `mode` option",
        "transformDirectives `env` option must be",
        "server functions cannot capture",
        "module can only export server functions",
        "import and export declarations are only allowed at the top level of a module",
        "A component ref cannot be an optional chain",
        "An <option>'s value, selected and text cannot be JSX",
    ] {
        assert!(
            errors.iter().any(|error| error.contains(kind)),
            "no error of kind {kind:?}"
        );
    }
}

/// The `.tsrx` probes are TSRX inputs: they get `tsrx-projection` and neither `refresh` nor
/// `source-names`; with or without a source map `transform` compiles them, reporting the error
/// of every one the TSRX frontend rejects; and the outcome of each is either an error or a
/// stylesheet (empty without a `<style>`), so the snapshot hashes `css` and `css_hash` for TSRX.
#[test]
fn tsrx_probes_are_tsrx_and_covered() {
    use solid_diff::{Coverage, rebuild_coverage};
    let inputs = solid_diff::inputs::discover();
    let probes: Vec<_> = inputs
        .iter()
        .filter(|input| input.path.components().any(|c| c.as_os_str() == "probes"))
        .filter(|input| input.filename.ends_with(".tsrx"))
        .collect();
    assert!(probes.len() >= 35, "only {} TSRX probes", probes.len());
    let tasks = all_tasks();
    let (mut errors, mut styled, mut reported, mut compiled) = (0, 0, 0, 0);
    for probe in &probes {
        assert_eq!(probe.kind, InputKind::Tsrx, "{}", probe.filename);
        let dom = tasks.iter().find(|task| task.name == "jsx/dom").unwrap();
        let outcome = solid_diff::Rebuilt.run(dom, probe);
        for task in &tasks {
            let applies = task.applies_to(probe);
            if task.name == "tsrx-projection" || task.name.starts_with("jsx/") {
                assert!(applies, "{} skips {}", task.name, probe.filename);
            }
            if task.name.starts_with("refresh/") || task.name.starts_with("source-names") {
                assert!(!applies, "{} runs on {}", task.name, probe.filename);
            }
            if matches!(
                task.name.as_str(),
                "jsx/dom" | "jsx/ssr" | "jsx/dom/source-map"
            ) {
                match rebuild_coverage(task, probe) {
                    Some(Coverage::Templates) => compiled += 1,
                    // The frontend's error.
                    Some(Coverage::NoTemplates) if outcome.error.is_some() => reported += 1,
                    // The `requireImportSource` skip.
                    Some(Coverage::NoTemplates) => {}
                    other => panic!("{} on {}: {other:?}", task.name, probe.filename),
                }
            }
        }
        // The output does not depend on `sourceMap`, but for the map.
        for (plain, mapped) in [
            ("jsx/dom", "jsx/dom/source-map"),
            ("jsx/ssr", "jsx/ssr/source-map"),
        ] {
            let plain = tasks.iter().find(|task| task.name == plain).unwrap();
            let mapped = tasks.iter().find(|task| task.name == mapped).unwrap();
            let (plain_out, mapped_out) = (
                solid_diff::Rebuilt.run(plain, probe),
                solid_diff::Rebuilt.run(mapped, probe),
            );
            assert_eq!(
                (plain_out.code, plain_out.error, plain_out.css),
                (mapped_out.code, mapped_out.error, mapped_out.css),
                "{} on {}",
                plain.name,
                probe.filename
            );
        }
        match (&outcome.error, &outcome.css) {
            (Some(_), _) => errors += 1,
            (None, Some(_)) => styled += usize::from(outcome.css_hash.is_some()),
            (None, None) => panic!("{}: a TSRX output without css", probe.filename),
        }
    }
    assert!(reported >= 42, "only {reported} frontend errors reported");
    assert!(compiled >= 36, "only {compiled} TSRX probe compiles");
    assert!(errors >= 12, "only {errors} TSRX error probes");
    assert!(styled >= 9, "only {styled} TSRX probes with a scoped style");
}
