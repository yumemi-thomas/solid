//! Positive controls: the harness must report a difference when one exists, in every field.

use solid_diff::{Compiler, Input, InputKind, Legacy, Outcome, Task, all_tasks, compare};

/// The legacy compiler with one planted change.
struct Mutant(fn(&Task, &mut Outcome));

impl Compiler for Mutant {
    fn name(&self) -> &'static str {
        "mutant"
    }

    fn run(&self, task: &Task, input: &Input) -> Outcome {
        let mut outcome = Legacy.run(task, input);
        (self.0)(task, &mut outcome);
        outcome
    }
}

fn inputs() -> Vec<Input> {
    vec![
        Input {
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
        },
    ]
}

/// Where the rebuild differs from legacy on purpose: the output changes of
/// `docs/simplification.md` that have landed (`docs/simplification-batch-1.md`). The checks that
/// hold the rebuild to legacy skip these, until the harness compares against a snapshot of the
/// rebuild instead (`docs/legacy-removal.md` §4.1).
fn intended_change(task: &Task, input: &Input) -> bool {
    // Step 1: legacy zeroes every TSRX span without a source map; the rebuild keeps them.
    let tsrx_spans = input.kind == InputKind::Tsrx && !task.name.contains("source-map");
    // Step 2: legacy keys built-in shadowing by span start, and generated TSRX tags share 0.
    let tsrx_shadowing =
        input.kind == InputKind::Tsrx && input.filename.starts_with("tsrx-shadow-");
    // Step 5: legacy's DOM and universal transforms report the last of several errors; the
    // rebuild stops at the first. Batch 5: the first in source order, in every mode (legacy
    // lowered a root nested in a declaration's root after the next statement's roots).
    let first_error = (!task.name.starts_with("jsx/ssr")
        && [
            "dom-error-call-declarator.tsx",
            "dom-error-last-class-field.tsx",
            "dom-error-last-declarator.tsx",
            "dom-error-wrapped-declarator.tsx",
            "dynamic-error-declarators.tsx",
        ]
        .contains(&input.filename.as_str()))
        || input.filename == "dom-removed-nested.tsx";
    // Step 6: a fragment class arrow's `this` capture goes in the arrow (legacy never declared
    // it, or declared it in a later method).
    let fragment_arrow = task.name.starts_with("jsx/dom") || task.name == "vite/client-dev";
    let fragment_arrow = fragment_arrow
        && [
            "dom-this-fragment-arrow.tsx",
            "dom-this-fragment-arrows-method.tsx",
        ]
        .contains(&input.filename.as_str());
    // Step 16: an SSR statement root's temps are declared before its statement, not in a
    // function body legacy's walk entered first.
    let ssr_temps = (task.name.starts_with("jsx/ssr") || task.name == "vite/ssr")
        && (input
            .path
            .ends_with("solid-primitives@94c849d5292a/packages/date/dev/lib.tsx")
            || [
                "dom-this-function-top-statement.tsx",
                "ssr-attrs-runtime.tsx",
                "ssr-components-statements.tsx",
                "ssr-holes-beside.tsx",
                "ssr-holes-stolen-setup-value.tsx",
                "ssr-holes-stolen-setup.tsx",
                "ssr-nested-stolen-setup.tsx",
                "ssr-stolen-setup-attribute-arrow-hydratable.tsx",
                "ssr-stolen-setup-attribute-arrow.tsx",
                "ssr-stolen-setup-capture-declarator.tsx",
                "ssr-stolen-setup-capture-later.tsx",
                "ssr-stolen-setup-marked-attribute.tsx",
                "ssr-this-capture-two-declarators.tsx",
                "universal-declarators.tsx",
                "universal-nested-inline.tsx",
                "universal-this.tsx",
            ]
            .contains(&input.filename.as_str()));
    // Batch 5, C2: universal output keeps a nested root's own `this` tag as the DOM does, and
    // the root's other captures do not join its parent's (legacy captured both with the parent's
    // `_self$` when it lowered the root inline, in the middle of its parent).
    let universal_this_tag = (task.name.starts_with("jsx/universal")
        || task.name.starts_with("jsx/dynamic"))
        && ["universal-this-tags.tsx", "universal-this.tsx"].contains(&input.filename.as_str());
    // Batch 5, C4: universal-this-tags.tsx compiles in SSR (legacy declared a hole's temp in
    // a hoisted props getter and read the class method's `this` in a function's nested root).
    let ssr_this_tags = (task.name.starts_with("jsx/ssr") || task.name == "vite/ssr")
        && input.filename == "universal-this-tags.tsx";
    // Step 7: a bare `this` as a ref or handler is the captured value, a callable ref (legacy
    // read its `_self$` as an assignable binding, and assigned the `const`).
    let this_ref =
        ["dom-this-ref.tsx", "dom-this-ref-forms.tsx"].contains(&input.filename.as_str());
    // Step 8: a hole claims no node inside its run as its marker (legacy claimed a folded value
    // the run inserts, and never declared it).
    let claimed_marker = [
        "dom-marker-claim-component.tsx",
        "dom-marker-claim-run.tsx",
        "dom-static-child-marker-reused.tsx",
    ]
    .contains(&input.filename.as_str());
    // Step 9: a nested SSR template of one part keeps its ref temps, assigned before its name
    // (legacy wrote the name alone and dropped them).
    let nested_ref = task.name.starts_with("jsx/ssr")
        && (input
            .path
            .ends_with("web/test/hydration/ref-snapshot-read-5232.spec.tsx")
            || [
                "ssr-nested-ref-one-part.tsx",
                "ssr-nested-ref-dropped.tsx",
                "ssr-nested-temps-dropped-root.tsx",
            ]
            .contains(&input.filename.as_str()));
    // Step 10: `hoistProps` never captures the `Array` and `undefined` the builder generates
    // (legacy captured a binding of that name, or kept the literal for it).
    let generated_globals = (task.name.starts_with("jsx/ssr") || task.name == "vite/ssr")
        && [
            "ssr-hoist-props-array.tsx",
            "ssr-hoist-props-shadowed-undefined.tsx",
        ]
        .contains(&input.filename.as_str());
    // Step 13: an `import` or `export` outside the module top is a compile error (legacy read
    // the import's bindings as locals, and walked the export's declaration as a statement).
    let module_declaration = task.name.starts_with("jsx/") || task.name.starts_with("vite/");
    let module_declaration = module_declaration
        && [
            "dom-labeled-import.tsx",
            "ssr-export-in-function.tsx",
            "ssr-import-in-function-hoist-props.tsx",
        ]
        .contains(&input.filename.as_str());
    // Step 12: of several `value` (or `selected`) attributes on an `<option>`, or `value`s on a
    // `<select>`, SSR selection reads the last, as its markup does (legacy read one as written
    // and another as the value).
    let several_values = (task.name.starts_with("jsx/ssr") || task.name == "vite/ssr")
        && [
            "ssr-option-several-values.tsx",
            "ssr-select-several-values-runtime.tsx",
        ]
        .contains(&input.filename.as_str());
    // Objects: an object attribute with a method or an accessor is not split, and an object
    // handler's values are not folded (legacy split the first, and folded the second in place).
    let objects = [
        "dom-attrs-object-method.tsx",
        "dom-attrs-object-getter.tsx",
        "dom-attrs-object-handler-fold.tsx",
    ]
    .contains(&input.filename.as_str());
    // Batch 3, step 1 (`docs/simplification-batch-3.md`): a `prop:` name that is not an
    // identifier is written as a computed member; legacy wrote `_el$.max-length`.
    let dashed_prop = input.filename == "dom-prop-dashed-names.tsx";
    // Batch 3, step 2: a member tag that does not start with a value is a compile error, and the
    // printer keeps the parentheses legacy dropped.
    let fuzz_defects = [
        "dom-error-keyword-member-tag.tsx",
        "dom-error-dashed-member-tag.tsx",
        "print-parenthesized-operands.tsx",
    ]
    .contains(&input.filename.as_str());
    // Batch 3, step 3: a value that folds to text through a binding is template text and ends a
    // run of holes (legacy inserted it as a hole with no marker, out of source order).
    let folded_text = (task.name.starts_with("jsx/dom")
        || task.name.starts_with("jsx/dynamic")
        || task.name == "vite/client-dev")
        && [
            "dom-child-order-folded.tsx",
            "dom-holes-values.tsx",
            "dom-marker-claim-component.tsx",
            "dom-static-child-marker-reused.tsx",
        ]
        .contains(&input.filename.as_str());
    // Batch 6, step 1: a value that folds to the empty string is no child, in every mode
    // (legacy inserted it as a hole, out of source order).
    let empty_value = input.filename == "dom-child-order-empty-folded.tsx";
    // Batch 6, step 2: SSR writes as they are a bound select's object value and a hydratable
    // `textContent`'s `value || " "`; a boolean child property writes no content (legacy
    // folded, lowered or wrote them).
    let ssr_values = (task.name.starts_with("jsx/ssr") || task.name == "vite/ssr")
        && [
            "ssr-select-written-values.tsx",
            "ssr-child-property-forms.tsx",
        ]
        .contains(&input.filename.as_str());
    // Batch 6, step 2: a class object with a key that has no text is written whole, scoping
    // decides built-in shadowing (step 11), a marked `<Show>` keeps the component, and a
    // written arrow call is not split out of a getter (legacy dropped the key, registered
    // type-only imports, lowered the marked `<Show>`, and split the call).
    let kept_as_written = [
        "dom-attrs-object-key-without-text.tsx",
        "dom-builtin-type-shadow.tsx",
        "dom-show-marked-element.tsx",
        "ssr-component-fragment-arrow-call.tsx",
    ]
    .contains(&input.filename.as_str());
    // Step 19: dynamic mode's DOM half compiles as `generate: "dom"` does: dev checks without
    // hydration, and source names in dev (legacy wrote neither).
    let dynamic_dev = task.name.starts_with("jsx/dynamic") && task.name.contains("dev");
    // An unknown `generate` mode on a TSRX module is the mode's error (legacy parsed the TSRX
    // as TSX and reported a parse error).
    let unknown_generate = task.name == "jsx/unsupported-generate" && input.kind == InputKind::Tsrx;
    // Bindings: scoping and source order answer what legacy's walk saw differently (a namespace
    // `var` stays in the namespace, an earlier declarator is learned, and a nested root reads a
    // later `const` folded in every mode).
    let bindings = [
        "dom-nested-late-binding.tsx",
        "dom-static-fallback-namespace.tsx",
        "dom-static-fallback-split.tsx",
    ]
    .contains(&input.filename.as_str());
    // An `&&` whose left holds JSX is not memoized (legacy read the left twice, and built its
    // JSX twice).
    let copied = [
        "dom-nested-copied.tsx",
        "dom-static-mixed.tsx",
        "universal-fuzz-findings.tsx",
    ]
    .contains(&input.filename.as_str());
    // An assignable ref target holding JSX has its object and key evaluated once, into temps,
    // and keeps its assignment (legacy read it twice, building its JSX twice, to assign it).
    let ref_jsx = input.filename == "dom-nested-ref-assignable.tsx";
    // A JSX element written as an attribute value is the container it means (legacy raised
    // "JSX attribute values are not implemented yet").
    let attribute_jsx = input.filename == "dom-show-jsx-fallback.tsx";
    // A bare or boolean textarea default value is empty content, not a `{true}` hole.
    let textarea = input.filename == "dom-textarea-boolean.tsx";
    // An SSR `children` object is written as it is (legacy folded its values in place).
    let children_object = (task.name.starts_with("jsx/ssr") || task.name == "vite/ssr")
        && input.filename == "ssr-children-object-fold.tsx";
    // A `<Show>` callback with a bare parameter read, a shape-deciding `u()` or a static marker
    // keeps the component (legacy lowered it).
    let show_kept = [
        "dom-show-callback-bare.tsx",
        "dom-show-callback-marked.tsx",
        "dom-show-callback-marked-body.tsx",
        "dom-show-callback-shape.tsx",
    ]
    .contains(&input.filename.as_str());
    // Batch 4 follow-up A: a component ref that is an optional chain other than `a?.b` is a
    // compile error (legacy dropped the prop), and `a?.b!` keeps `a?.b`'s guarded assignment
    // (legacy dropped it: oxc keeps the `!` in the chain). The Babel `components` fixtures
    // write two such refs.
    let ref_optional = (task.name.starts_with("jsx/") || task.name.starts_with("vite/"))
        && ([
            "dom-error-ref-optional-call.tsx",
            "dom-error-ref-optional-computed.tsx",
            "dom-error-ref-optional-deep.tsx",
            "dom-error-ref-optional-nested.tsx",
            "dom-ref-optional-kept.tsx",
        ]
        .contains(&input.filename.as_str())
            || input
                .path
                .ends_with("babel-plugin/test/__dom_fixtures__/components/code.js")
            || input
                .path
                .ends_with("babel-plugin/test/__universal_fixtures__/components/code.js"));
    // Batch 5, C5d: a class inside a root compiles; `this` in its members is the instance
    // (legacy lowered its property values with the deferred walk, out of source order, and read
    // a `_self$` declared elsewhere or not at all).
    let class_inside_root = input.filename == "dom-class-inside-root.tsx";
    // A fragment in a condition branch that does more than pass its value on is a value of its
    // own, so the universal test is memoized, as in DOM output and Babel's (legacy's universal
    // walk read the fragment's lowered value as static).
    let branch_fragment_value = (task.name.starts_with("jsx/universal")
        || task.name.starts_with("jsx/dynamic"))
        && [
            "universal-conditions-deep-object.tsx",
            "universal-condition-branch-fragment-value.tsx",
        ]
        .contains(&input.filename.as_str());
    tsrx_spans
        || tsrx_shadowing
        || class_inside_root
        || branch_fragment_value
        || ref_optional
        || show_kept
        || children_object
        || textarea
        || attribute_jsx
        || ref_jsx
        || copied
        || bindings
        || dynamic_dev
        || unknown_generate
        || module_declaration
        || several_values
        || objects
        || first_error
        || fragment_arrow
        || ssr_temps
        || this_ref
        || universal_this_tag
        || ssr_this_tags
        || claimed_marker
        || nested_ref
        || generated_globals
        || dashed_prop
        || fuzz_defects
        || folded_text
        || empty_value
        || ssr_values
        || kept_as_written
}

/// Step 4: legacy's DOM spans a fragment's array like its first child, the rebuild like the
/// fragment (as universal and SSR output already did). Only the map moves, so in these tasks the
/// code, and every field but the map, must still agree.
fn fragment_array_spans(task: &Task) -> bool {
    task.name == "jsx/dom/source-map" || task.name == "vite/client-dev"
}

/// The rebuild's outcome is legacy's up to numbering (`solid_diff::canonical`: batch 5 lays
/// roots out in source order, legacy in its walks' order), except where [`intended_change`] says
/// it moved, and except for the maps of [`fragment_array_spans`].
fn assert_agrees(task: &Task, input: &Input) {
    if intended_change(task, input) {
        return;
    }
    let mut rebuilt = solid_diff::Rebuilt.run(task, input);
    let mut legacy = Legacy.run(task, input);
    if fragment_array_spans(task) {
        rebuilt.map = None;
        legacy.map = None;
    }
    if rebuilt != legacy {
        assert_eq!(
            solid_diff::canonical(&rebuilt, &input.filename),
            solid_diff::canonical(&legacy, &input.filename),
            "{} on {:?}",
            task.name,
            input.path
        );
    }
}

fn differences(mutant: Mutant) -> Vec<(String, &'static str)> {
    compare(&Legacy, &mutant, &inputs(), &all_tasks(), 1)
        .differences
        .into_iter()
        .map(|d| (d.task, d.field))
        .collect()
}

#[test]
fn identical_compilers_agree() {
    let report = compare(&Legacy, &Legacy, &inputs(), &all_tasks(), 2);
    assert!(
        report.comparisons > 40,
        "too few comparisons: {}",
        report.comparisons
    );
    assert!(report.differences.is_empty(), "{:?}", report.differences);
}

#[test]
fn a_code_change_in_one_task_is_reported_for_that_task_only() {
    let found = differences(Mutant(|task, out| {
        if task.name == "jsx/ssr" {
            out.code.push(' ');
        }
    }));
    assert_eq!(found, vec![("jsx/ssr".to_owned(), "code")]);
}

#[test]
fn every_field_is_compared() {
    let found = differences(Mutant(|task, out| match task.name.as_str() {
        "jsx/dom/source-map" => out.map = Some("{}".into()),
        "lazy" => out.css = Some("x".into()),
        "refresh/vite" => out.css_hash = Some("x".into()),
        "server-fn/server" => out.meta = Some("valid=false".into()),
        "jsx/dom" => out.error = Some("boom".into()),
        _ => {}
    }));
    let fields: Vec<_> = found.iter().map(|(_, field)| *field).collect();
    for field in ["map", "css", "css_hash", "meta", "error"] {
        assert!(fields.contains(&field), "{field} not compared: {found:?}");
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

/// The rebuilt `lazy` export is exercised: it rewrites real inputs, and agrees with legacy on them.
#[test]
fn rebuilt_lazy_rewrites_real_inputs() {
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
    for input in rewritten {
        assert_eq!(
            solid_diff::Rebuilt.run(&task, input),
            Legacy.run(&task, input)
        );
    }
}

/// The rebuilt `refresh` export is exercised: under every option variant it rewrites real
/// inputs (registrations, render fixes, reloads), and agrees with legacy on each of them.
#[test]
fn rebuilt_refresh_rewrites_real_inputs() {
    let inputs = solid_diff::inputs::discover();
    for task in all_tasks()
        .into_iter()
        .filter(|t| t.name.starts_with("refresh/"))
    {
        let mut rewritten = 0;
        let mut errors = 0;
        for input in inputs.iter().filter(|input| task.applies_to(input)) {
            let rebuilt = solid_diff::Rebuilt.run(&task, input);
            if intended_change(&task, input) {
                continue;
            }
            assert_eq!(
                rebuilt,
                Legacy.run(&task, input),
                "{} on {:?}",
                task.name,
                input.path
            );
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

/// The rebuilt `source-names` export is exercised: in every option set it rewrites real inputs
/// and the probes, and agrees with legacy on them.
#[test]
fn rebuilt_source_names_rewrites_real_inputs() {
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
        for input in rewritten {
            assert_eq!(
                solid_diff::Rebuilt.run(&task, input),
                Legacy.run(&task, input),
                "{}: {}",
                task.name,
                input.path.display()
            );
        }
    }
}

/// The rebuilt `transformDirectives` is exercised: in every option set it extracts functions
/// from many inputs (fixtures, probes, corpus) and agrees with legacy on each, and the client
/// build's dead-code removal takes code out of the probes written for it.
#[test]
fn rebuilt_directives_extract_functions_from_real_inputs() {
    let inputs = solid_diff::inputs::discover();
    for task in all_tasks()
        .into_iter()
        .filter(|t| t.name.starts_with("server-fn/"))
    {
        let mut extracted = 0;
        let mut rejected = 0;
        for input in inputs.iter().filter(|input| task.applies_to(input)) {
            let rebuilt = solid_diff::Rebuilt.run(&task, input);
            if intended_change(&task, input) {
                continue;
            }
            assert_eq!(
                rebuilt,
                Legacy.run(&task, input),
                "{}: {}",
                task.name,
                input.path.display()
            );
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

/// A custom directive (`directive: "use action"`) behaves as the default one does, on every
/// directives probe and fixture rewritten to use it.
#[test]
fn rebuilt_directives_honor_a_custom_directive() {
    let inputs: Vec<_> = solid_diff::inputs::discover()
        .into_iter()
        .filter(|input| {
            input.filename.starts_with("server-fn-")
                || input.path.to_string_lossy().contains("directives")
        })
        .filter(|input| input.mentions("use server"))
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
            let options = || solidjs_compiler::TransformDirectivesOptions {
                filename: Some(input.filename.clone()),
                root: Some("/".into()),
                mode: Some(mode.into()),
                env: env.map(Into::into),
                directive: Some("use action".into()),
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
                        (out.code, out.map, out.valid, functions)
                    })
                    .map_err(|error| error.reason.clone())
            };
            let legacy = summary(solidjs_compiler::legacy::transform_directives(
                source.clone(),
                Some(options()),
            ));
            let rebuilt = summary(solidjs_compiler::rebuilt::transform_directives(
                &source,
                Some(&options()),
            ));
            if legacy
                .as_ref()
                .is_ok_and(|(_, _, _, functions)| !functions.is_empty())
            {
                extracted += 1;
            }
            assert_eq!(rebuilt, legacy, "{mode}: {}", input.path.display());
        }
    }
    assert!(extracted >= 100, "only {extracted} runs extract");
}

/// The rebuilt `transform` is exercised: under every DOM option variant it compiles real inputs
/// (not just probes) with templates and with component calls, and agrees with legacy on every input it compiles.
#[test]
fn rebuilt_transform_compiles_real_inputs() {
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
                    if matches!(coverage, Coverage::Fallback(_)) {
                        continue;
                    }
                    assert_agrees(task, input);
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

/// A module is compiled by the rebuild only as a whole: one unported root sends all of it to
/// legacy, and so does a binding the static-values fact cannot answer.
#[test]
fn rebuilt_transform_falls_back_per_module() {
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
    // A fragment child of a native element is legacy's compile error, reported by the rebuild.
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
    // C5d: a class inside a root compiles.
    for probe in ["dom-nested-class.tsx", "dom-class-inside-root.tsx"] {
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

/// The syntactic precheck only refuses what the plan builder refuses: on every input it rejects,
/// building the plans after a full analysis is unsupported too, with the DOM's facts and with
/// SSR's, and for universal output.
#[test]
fn precheck_refuses_only_what_the_builder_refuses() {
    use solid_semantic::{CollectAt, Needs, Options};
    let inputs = solid_diff::inputs::discover();
    let built_ins = solid_compile::default_built_ins();
    let options = solid_plan::PlanOptions {
        wrap_conditionals: true,
        built_ins: &built_ins,
        lower_show: Some("@solidjs/web"),
        universal: false,
        memo_wrapper: true,
        dom_elements: None,
    };
    // No real input reaches a precheck refusal any more: these handwritten ones do.
    let handwritten: Vec<(std::path::PathBuf, String)> = [
        "class K { [(<p />).x] = 1; }",
        "export const a = <div>{new (class { [(<i />).k] = 1; })()}</div>;",
    ]
    .iter()
    .enumerate()
    .map(|(index, source)| {
        (
            format!("handwritten-{index}.tsx").into(),
            (*source).to_owned(),
        )
    })
    .collect();
    let sources = inputs
        .iter()
        .filter(|input| input.kind == InputKind::Jsx)
        .map(|input| (input.path.clone(), input.source.clone()))
        .chain(handwritten);
    let mut refused = 0;
    for (path, source) in sources {
        let filename = path.file_name().unwrap().to_string_lossy().into_owned();
        let allocator = oxc_allocator::Allocator::default();
        let document = solid_kernel::Document::new(&source, &filename);
        let Ok(mut module) = solid_syntax::parse(&allocator, &document) else {
            continue;
        };
        solid_syntax::normalize_jsx_attribute_values(&allocator, &mut module.program);
        // A compile error (`Rejected::Error`) is not a refusal.
        if !matches!(
            solid_plan::precheck(&module, &options),
            Err(solid_plan::Rejected::Unsupported(_))
        ) {
            continue;
        }
        refused += 1;
        let built_ins = solid_compile::DEFAULT_BUILT_INS;
        // The DOM's static-value timing and SSR's, and the universal plan (the DOM's timing).
        for (collect_at, universal) in [
            (CollectAt::StatementEnd, false),
            (CollectAt::StatementStart, false),
            (CollectAt::StatementEnd, true),
        ] {
            let options = solid_plan::PlanOptions {
                universal,
                ..options.clone()
            };
            let facts = solid_semantic::analyze(
                &module,
                Needs::JSX | Needs::STATIC_VALUES | Needs::BUILTIN_SHADOWING | Needs::SHOW,
                &Options {
                    built_ins: &built_ins,
                    lower_show: Some("@solidjs/web"),
                    collect_at,
                    ..Options::default()
                },
            );
            assert!(
                solid_plan::build(&module, &facts, &options).is_err(),
                "precheck refused {path:?}, the builder did not ({collect_at:?}, universal {universal})",
            );
        }
    }
    eprintln!("precheck refused {refused}");
    assert!(refused >= 2, "only {refused} refused");
}

/// Nested roots are exercised: the rebuild compiles real inputs whose roots hold roots in their
/// expressions (the `rebuilt_transform_compiles_real_inputs` control checks they agree).
#[test]
fn rebuilt_transform_compiles_real_nested_roots() {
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

/// The rebuilt SSR `transform` is exercised: under every SSR option variant it compiles real
/// inputs with templates and with component calls only, and agrees with legacy on every input it
/// compiles.
#[test]
fn rebuilt_ssr_transform_compiles_real_inputs() {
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
                    if matches!(coverage, Coverage::Fallback(_)) {
                        continue;
                    }
                    assert_agrees(task, input);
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

/// What the rebuilt SSR `transform` compiles and refuses, on its probes.
#[test]
fn rebuilt_ssr_transform_probes() {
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

/// The rebuilt universal `transform` is exercised: under every universal option variant it
/// compiles real inputs with `createElement` calls, and agrees with legacy on every input it
/// compiles.
#[test]
fn rebuilt_universal_transform_compiles_real_inputs() {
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
                    if matches!(coverage, Coverage::Fallback(_)) {
                        continue;
                    }
                    assert_agrees(task, input);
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

/// What the rebuilt universal `transform` compiles and refuses, on its probes.
#[test]
fn rebuilt_universal_transform_probes() {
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

/// Error parity: over the probes, the rebuild raises every kind of error it implements itself,
/// with legacy's message and position: parse errors, removed 1.x attributes, the validator,
/// fragment children, the server-function rules, and option errors.
#[test]
fn rebuilt_errors_match_legacy() {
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
    // The intended changes are left out: TSRX error positions without a source map (step 1),
    // checked against legacy's with a source map below, and the first of several errors
    // (step 5).
    let (tsrx, inputs): (Vec<_>, Vec<_>) = inputs
        .into_iter()
        .filter(|input| {
            input.kind == InputKind::Tsrx || !tasks.iter().any(|task| intended_change(task, input))
        })
        .partition(|input| input.kind == InputKind::Tsrx);
    let report = solid_diff::errors::error_parity(&inputs, &tasks, 4);
    let disagreed: Vec<_> = report
        .classes
        .iter()
        .filter(|(_, class)| class.differed > 0)
        .collect();
    assert!(disagreed.is_empty(), "{disagreed:?}");
    let mapped: Vec<_> = all_tasks()
        .into_iter()
        .filter(|task| {
            tasks.iter().any(|t| t.name == task.name) && !intended_change(task, &tsrx[0])
        })
        .collect();
    let tsrx_report = solid_diff::errors::error_parity(&tsrx, &mapped, 4);
    assert!(
        tsrx_report
            .classes
            .values()
            .all(|class| class.differed == 0),
        "{:?}",
        tsrx_report.classes
    );
    let map_task = tasks
        .iter()
        .find(|task| task.name == "jsx/dom/source-map")
        .unwrap();
    for probe in &tsrx {
        let dom = tasks.iter().find(|task| task.name == "jsx/dom").unwrap();
        assert_eq!(
            solid_diff::Rebuilt.run(dom, probe).error,
            Legacy.run(map_task, probe).error,
            "{:?}",
            probe.path
        );
    }
    for kind in [
        "on <_> was removed in Solid",
        "namespace, which was removed in Solid",
        "The HTML provided is malformed",
        "Fragments can only be used top level in JSX",
        "Fragments and spread children are not implemented yet",
        "Expected corresponding JSX closing tag",
        "Unterminated string",
        "Identifiers in JSX cannot contain hyphens",
        "Missing initializer in const declaration",
        "Unexpected token",
        "transformRefresh _ option must be",
        "transformRefresh does not support",
        "transformDirectives requires a _ option of",
        "transformDirectives _ option must be",
        "transformDirectives requires a _ option",
        "server functions cannot capture",
        "module can only export server functions",
    ] {
        let rebuilt: usize = report
            .classes
            .iter()
            .filter(|(class, _)| class.contains(kind))
            .map(|(_, class)| class.rebuilt)
            .sum();
        assert!(
            rebuilt > 0,
            "no error of kind {kind:?} raised by the rebuild"
        );
    }
}

/// The `.tsrx` probes are TSRX inputs: they get `tsrx-projection` and neither `refresh` nor
/// `source-names`; with or without a source map the rebuilt `transform` compiles them (slices
/// S3 to S6, and simplification steps 1 and 2), reporting the error of every one the TSRX
/// frontend rejects; and legacy's outcome on each is
/// either an error or a stylesheet (empty without a `<style>`), so the harness compares `css`
/// and `css_hash` for TSRX.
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
        let legacy = Legacy.run(dom, probe);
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
                    // The frontend's error, which legacy reports too.
                    Some(Coverage::NoTemplates) if legacy.error.is_some() => reported += 1,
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
            if [plain, mapped]
                .iter()
                .any(|task| matches!(rebuild_coverage(task, probe), Some(Coverage::Fallback(_))))
            {
                continue;
            }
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
        match (&legacy.error, &legacy.css) {
            (Some(_), _) => errors += 1,
            (None, Some(_)) => styled += usize::from(legacy.css_hash.is_some()),
            (None, None) => panic!("{}: a TSRX output without css", probe.filename),
        }
    }
    assert!(reported >= 42, "only {reported} frontend errors reported");
    assert!(compiled >= 36, "only {compiled} TSRX probe compiles");
    assert!(errors >= 12, "only {errors} TSRX error probes");
    assert!(styled >= 9, "only {styled} TSRX probes with a scoped style");
}
