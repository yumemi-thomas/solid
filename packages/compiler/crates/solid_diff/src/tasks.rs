//! The tasks: every public compiler function, under every option that changes its output.
//!
//! JSX tasks start from a mode and change one option each, so a difference
//! names the option that caused it.

use solidjs_compiler::{
    RefreshPassOption, TransformDirectivesOptions, TransformLazyOptions, TransformOptions,
    TransformPassesOption, TransformRefreshOptions, TransformResult, TransformSourceNamesOptions,
    legacy,
};

use crate::{Input, InputKind, Outcome, dom_renderer, either_bool, either_name, source_names_all};

type Export<O, R> = fn(String, Option<O>) -> napi::Result<R>;

/// One implementation of each public export, as the napi binding exposes them.
pub struct Exports {
    pub transform: Export<TransformOptions, TransformResult>,
    pub lazy: Export<TransformLazyOptions, TransformResult>,
    pub refresh: Export<TransformRefreshOptions, TransformResult>,
    pub directives: Export<TransformDirectivesOptions, solidjs_compiler::TransformDirectivesResult>,
    pub source_names: Export<TransformSourceNamesOptions, TransformResult>,
}

/// Today's compiler.
pub const LEGACY: Exports = Exports {
    transform: legacy::transform,
    lazy: legacy::transform_lazy,
    refresh: legacy::transform_refresh,
    directives: legacy::transform_directives,
    source_names: legacy::transform_source_names,
};

/// The rebuild: every export on the rebuilt pipeline (`transform` where it implements the
/// module).
pub const REBUILT: Exports = Exports {
    // The rebuild where it implements the module, legacy for the rest.
    transform: |code, options| {
        solidjs_compiler::rebuilt::try_transform(&code, options.as_ref())
            .unwrap_or_else(|| legacy::transform(code, options))
    },
    lazy: |code, options| solidjs_compiler::rebuilt::transform_lazy(&code, options.as_ref()),
    refresh: |code, options| solidjs_compiler::rebuilt::transform_refresh(&code, options.as_ref()),
    source_names: |code, options| {
        solidjs_compiler::rebuilt::transform_source_names(&code, options.as_ref())
    },
    directives: |code, options| {
        solidjs_compiler::rebuilt::transform_directives(&code, options.as_ref())
    },
};

pub enum TaskKind {
    /// `transform()`; the function adjusts the options after `filename` is set.
    Transform(fn(&mut TransformOptions)),
    Lazy {
        source_map: bool,
    },
    Refresh(fn(&mut TransformRefreshOptions)),
    Directives(fn(&mut TransformDirectivesOptions)),
    /// `transformSourceNames`; the function adjusts the options after `filename` and `root`.
    SourceNames(fn(&mut TransformSourceNamesOptions)),
    TsrxProjection,
    /// lazy → refresh (client only) → transform, as `@solidjs/vite-plugin` chains them.
    ViteChain {
        ssr: bool,
    },
}

pub struct Task {
    pub name: String,
    pub kind: TaskKind,
}

impl Task {
    pub fn applies_to(&self, input: &Input) -> bool {
        match &self.kind {
            TaskKind::Transform(_) | TaskKind::ViteChain { .. } => input.kind != InputKind::Script,
            TaskKind::Lazy { .. } => true,
            TaskKind::Refresh(_) => input.kind == InputKind::Jsx,
            TaskKind::Directives(_) => input.mentions("use server"),
            TaskKind::SourceNames(_) => input.kind != InputKind::Tsrx,
            TaskKind::TsrxProjection => input.kind == InputKind::Tsrx,
        }
    }
}

fn task(name: &str, kind: TaskKind) -> Task {
    Task {
        name: name.to_owned(),
        kind,
    }
}

fn jsx(name: &str, adjust: fn(&mut TransformOptions)) -> Task {
    task(&format!("jsx/{name}"), TaskKind::Transform(adjust))
}

const DOM_ELEMENTS: &[&str] = &[
    "a",
    "article",
    "aside",
    "b",
    "button",
    "canvas",
    "code",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "em",
    "fieldset",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "i",
    "iframe",
    "img",
    "input",
    "kbd",
    "label",
    "legend",
    "li",
    "main",
    "nav",
    "ol",
    "option",
    "output",
    "p",
    "pre",
    "section",
    "select",
    "slot",
    "small",
    "span",
    "strong",
    "summary",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "th",
    "thead",
    "tr",
    "ul",
    "video",
    "svg",
    "g",
    "path",
    "rect",
    "circle",
    "line",
    "polyline",
    "polygon",
    "defs",
    "linearGradient",
    "stop",
    "use",
    "text",
    "mask",
    "clipPath",
];

/// The `jsx/universal` task's options, which its variants change one at a time.
fn universal(options: &mut TransformOptions) {
    options.generate = Some("universal".into());
    options.module_name = Some("r-custom".into());
}

/// The `jsx/dynamic` task's options: the DOM renderer takes `DOM_ELEMENTS`.
fn dynamic(options: &mut TransformOptions) {
    options.generate = Some("dynamic".into());
    options.module_name = Some("r-custom".into());
    options.renderers = dom_renderer(DOM_ELEMENTS);
}

pub fn all_tasks() -> Vec<Task> {
    vec![
        // Modes.
        jsx("dom", |_| {}),
        jsx("dom-hydratable", |o| o.hydratable = Some(true)),
        jsx("dom-hydratable-dev", |o| {
            o.hydratable = Some(true);
            o.dev = Some(true);
        }),
        jsx("ssr", |o| o.generate = Some("ssr".into())),
        jsx("ssr-hydratable", |o| {
            o.generate = Some("ssr".into());
            o.hydratable = Some(true);
        }),
        jsx("universal", universal),
        jsx("dynamic", dynamic),
        jsx("dynamic-hydratable", |o| {
            dynamic(o);
            o.hydratable = Some(true);
        }),
        jsx("dynamic-hydratable-dev", |o| {
            dynamic(o);
            o.hydratable = Some(true);
            o.dev = Some(true);
        }),
        jsx("dynamic/dev", |o| {
            dynamic(o);
            o.dev = Some(true);
        }),
        // One DOM option at a time.
        jsx("dom/source-names", |o| {
            o.source_names = source_names_all();
            o.root = Some("/".into());
        }),
        jsx("dom/source-map", |o| o.source_map = Some(true)),
        // Dev output without hydration: `strictHandler`, `setStatefulProperty`, names.
        jsx("dom/dev", |o| o.dev = Some(true)),
        jsx("dom/no-wrap-conditionals", |o| {
            o.wrap_conditionals = Some(false)
        }),
        jsx("dom/no-delegate-events", |o| {
            o.delegate_events = Some(false)
        }),
        jsx("dom/delegated-events", |o| {
            o.delegated_events = Some(vec!["pointerdown".into()])
        }),
        jsx("dom/omit-quotes-off", |o| o.omit_quotes = Some(false)),
        jsx("dom/omit-attribute-spacing-off", |o| {
            o.omit_attribute_spacing = Some(false)
        }),
        jsx("dom/no-inline-styles", |o| o.inline_styles = Some(false)),
        jsx("dom/effect-wrapper-off", |o| {
            o.effect_wrapper = either_bool(false)
        }),
        jsx("dom/effect-wrapper-named", |o| {
            o.effect_wrapper = either_name("myEffect")
        }),
        jsx("dom/memo-wrapper-off", |o| {
            o.memo_wrapper = either_bool(false)
        }),
        jsx("dom/memo-wrapper-named", |o| {
            o.memo_wrapper = either_name("myMemo")
        }),
        jsx("dom/static-marker", |o| {
            o.static_marker = Some("@once".into())
        }),
        jsx("dom/no-context-custom-elements", |o| {
            o.context_to_custom_elements = Some(false)
        }),
        jsx("dom/validate-off", |o| o.validate = Some(false)),
        jsx("dom/omit-nested-closing-tags", |o| {
            o.omit_nested_closing_tags = Some(true)
        }),
        jsx("dom/keep-last-closing-tag", |o| {
            o.omit_last_closing_tag = Some(false)
        }),
        jsx("dom/require-import-source", |o| {
            o.require_import_source = Some("solid-js".into())
        }),
        jsx("dom/built-ins", |o| {
            o.built_ins = Some(vec!["For".into(), "Show".into()])
        }),
        jsx("dom/module-name", |o| o.module_name = Some("r-dom".into())),
        jsx("dom/lower-show-off", |o| o.lower_show = Some(false)),
        jsx("dom/hoist-props-off", |o| o.hoist_props = Some(false)),
        jsx("dom/syntax-jsx", |o| o.syntax = Some("jsx".into())),
        // SSR options with their own code paths.
        jsx("ssr/source-names", |o| {
            o.generate = Some("ssr".into());
            o.source_names = source_names_all();
            o.root = Some("/".into());
        }),
        jsx("ssr/source-map", |o| {
            o.generate = Some("ssr".into());
            o.source_map = Some(true);
        }),
        // `vite/ssr`'s transform on its own: hydratable, with source maps.
        jsx("ssr-hydratable/source-map", |o| {
            o.generate = Some("ssr".into());
            o.hydratable = Some(true);
            o.source_map = Some(true);
        }),
        // Dev output: names, `<Show>` kept, the hoisted getters' receiver guard.
        jsx("ssr/dev", |o| {
            o.generate = Some("ssr".into());
            o.dev = Some(true);
        }),
        jsx("ssr/no-wrap-conditionals", |o| {
            o.generate = Some("ssr".into());
            o.wrap_conditionals = Some(false);
        }),
        jsx("ssr/hoist-props-off", |o| {
            o.generate = Some("ssr".into());
            o.hoist_props = Some(false);
        }),
        // The props getters without `hoistProps`, with source maps and with source names.
        jsx("ssr/hoist-props-off/source-map", |o| {
            o.generate = Some("ssr".into());
            o.hoist_props = Some(false);
            o.source_map = Some(true);
        }),
        jsx("ssr/hoist-props-off/source-names", |o| {
            o.generate = Some("ssr".into());
            o.hoist_props = Some(false);
            o.source_names = source_names_all();
            o.root = Some("/".into());
        }),
        jsx("universal/source-map", |o| {
            o.generate = Some("universal".into());
            o.source_map = Some(true);
        }),
        // Universal options with their own code paths, on the `r-custom` renderer.
        jsx("universal/effect-wrapper-off", |o| {
            universal(o);
            o.effect_wrapper = either_bool(false);
        }),
        jsx("universal/effect-wrapper-named", |o| {
            universal(o);
            o.effect_wrapper = either_name("myEffect");
        }),
        jsx("universal/memo-wrapper-off", |o| {
            universal(o);
            o.memo_wrapper = either_bool(false);
        }),
        jsx("universal/memo-wrapper-named", |o| {
            universal(o);
            o.memo_wrapper = either_name("myMemo");
        }),
        jsx("universal/no-wrap-conditionals", |o| {
            universal(o);
            o.wrap_conditionals = Some(false);
        }),
        jsx("universal/static-marker", |o| {
            universal(o);
            o.static_marker = Some("@once".into());
        }),
        jsx("universal/built-ins", |o| {
            universal(o);
            o.built_ins = Some(vec!["For".into(), "Show".into()]);
        }),
        jsx("universal/lower-show-off", |o| {
            universal(o);
            o.lower_show = Some(false);
        }),
        // Dynamic mode's own paths: spans (the fragment arrays of the two transforms), a DOM
        // renderer importing from the top module, and no DOM renderer at all (universal).
        jsx("dynamic/source-map", |o| {
            dynamic(o);
            o.source_map = Some(true);
        }),
        jsx("dynamic/renderer-module-default", |o| {
            dynamic(o);
            o.renderers = dom_renderer(DOM_ELEMENTS).map(|mut renderers| {
                renderers[0].module_name = None;
                renderers
            });
        }),
        jsx("dynamic/no-dom-renderer", |o| {
            dynamic(o);
            o.renderers = dom_renderer(DOM_ELEMENTS).map(|mut renderers| {
                renderers[0].name = "canvas".into();
                renderers
            });
        }),
        jsx("unsupported-generate", |o| {
            o.generate = Some("bogus".into())
        }),
        // The other passes.
        task("lazy", TaskKind::Lazy { source_map: false }),
        task("lazy/source-map", TaskKind::Lazy { source_map: true }),
        task(
            "refresh/vite",
            TaskKind::Refresh(|o| o.bundler = Some("vite".into())),
        ),
        task(
            "refresh/esm",
            TaskKind::Refresh(|o| o.bundler = Some("esm".into())),
        ),
        task(
            "refresh/webpack5",
            TaskKind::Refresh(|o| o.bundler = Some("webpack5".into())),
        ),
        task("refresh/standard", TaskKind::Refresh(|_| {})),
        task(
            "refresh/not-granular",
            TaskKind::Refresh(|o| o.granular = Some(false)),
        ),
        task(
            "refresh/no-fix-render",
            TaskKind::Refresh(|o| o.fix_render = Some(false)),
        ),
        task(
            "refresh/source-map",
            TaskKind::Refresh(|o| o.source_map = Some(true)),
        ),
        task(
            "refresh/no-filename",
            TaskKind::Refresh(|o| {
                o.filename = None;
                o.source_map = Some(true);
            }),
        ),
        task(
            "server-fn/server",
            TaskKind::Directives(|o| o.mode = Some("server".into())),
        ),
        task(
            "server-fn/client",
            TaskKind::Directives(|o| o.mode = Some("client".into())),
        ),
        task(
            "server-fn/server-dev",
            TaskKind::Directives(|o| {
                o.mode = Some("server".into());
                o.env = Some("development".into());
            }),
        ),
        task(
            "server-fn/source-map",
            TaskKind::Directives(|o| {
                o.mode = Some("server".into());
                o.source_map = Some(true);
            }),
        ),
        task(
            "server-fn/client-dev",
            TaskKind::Directives(|o| {
                o.mode = Some("client".into());
                o.env = Some("development".into());
            }),
        ),
        // Dead-code removal runs on the client only, so this is where its map is compared.
        task(
            "server-fn/client-source-map",
            TaskKind::Directives(|o| {
                o.mode = Some("client".into());
                o.source_map = Some(true);
            }),
        ),
        task(
            "server-fn/custom-runtime",
            TaskKind::Directives(|o| {
                o.mode = Some("server".into());
                o.register = Some(solidjs_compiler::DirectiveImportOption {
                    kind: Some("default".into()),
                    name: None,
                    source: "./runtime".into(),
                });
                o.create = Some(solidjs_compiler::DirectiveImportOption {
                    kind: None,
                    name: Some("makeReference".into()),
                    source: "./runtime".into(),
                });
            }),
        ),
        // Option errors, raised before any parse: each input gets the same message.
        task(
            "config/refresh-jsx",
            TaskKind::Refresh(|o| o.jsx = Some(true)),
        ),
        task(
            "config/server-fn-no-mode",
            TaskKind::Directives(|o| o.mode = None),
        ),
        task(
            "config/server-fn-bad-env",
            TaskKind::Directives(|o| {
                o.mode = Some("server".into());
                o.env = Some("staging".into());
            }),
        ),
        task(
            "config/server-fn-no-filename",
            TaskKind::Directives(|o| {
                o.mode = Some("client".into());
                o.filename = None;
            }),
        ),
        task("source-names", TaskKind::SourceNames(|_| {})),
        task(
            "source-names/source-map",
            TaskKind::SourceNames(|o| o.source_map = Some(true)),
        ),
        task(
            "source-names/no-locations",
            TaskKind::SourceNames(|o| o.locations = Some(false)),
        ),
        task(
            "source-names/cwd-root",
            TaskKind::SourceNames(|o| o.root = None),
        ),
        task(
            "source-names/no-filename",
            TaskKind::SourceNames(|o| o.filename = None),
        ),
        task("tsrx-projection", TaskKind::TsrxProjection),
        task("vite/client-dev", TaskKind::ViteChain { ssr: false }),
        task("vite/ssr", TaskKind::ViteChain { ssr: true }),
    ]
}

fn outcome_of(result: napi::Result<TransformResult>) -> Outcome {
    match result {
        Ok(out) => Outcome {
            code: out.code,
            map: out.map,
            css: out.css,
            css_hash: out.css_hash,
            ..Outcome::default()
        },
        Err(error) => Outcome {
            error: Some(error.reason.clone()),
            ..Outcome::default()
        },
    }
}

fn filename(input: &Input) -> Option<String> {
    Some(input.filename.clone())
}

/// Whether the rebuild implements `input` under a `transform` task (rather than falling back to
/// legacy), and whether its output then holds a template; `None` for the other tasks.
pub fn rebuild_coverage(task: &Task, input: &Input) -> Option<Coverage> {
    let TaskKind::Transform(adjust) = &task.kind else {
        return None;
    };
    let mut options = TransformOptions {
        filename: filename(input),
        ..Default::default()
    };
    adjust(&mut options);
    // DOM templates are `_$template(...)` calls, SSR ones `_tmpl$` strings, universal ones
    // `createElement` calls; SSR calls a component without a helper, so a module compiled with
    // JSX but no template calls one.
    let ssr = options.generate.as_deref() == Some("ssr");
    // Dynamic output holds either kind, a universal one `_$createElement2(` calls.
    let (template, other) = match options.generate.as_deref() {
        Some("ssr") => ("var _tmpl$", None),
        Some("universal") => ("_$createElement(", None),
        Some("dynamic") => ("_$template(", Some("_$createElement")),
        _ => ("_$template(", None),
    };
    Some(
        match solidjs_compiler::rebuilt::transform_or_reason(&input.source, Some(&options)) {
            Err(reason) => Coverage::Fallback(reason),
            Ok(Ok(out))
                if out.code.contains(template)
                    || other.is_some_and(|other| out.code.contains(other)) =>
            {
                Coverage::Templates
            }
            Ok(Ok(out)) if out.code.contains("_$createComponent(") => Coverage::Components,
            Ok(Ok(_)) if ssr && holds_jsx(input) => Coverage::Components,
            Ok(_) => Coverage::NoTemplates,
        },
    )
}

/// Whether the input parses and holds a JSX element or fragment.
fn holds_jsx(input: &Input) -> bool {
    struct Find(bool);
    impl<'a> oxc_ast_visit::Visit<'a> for Find {
        fn visit_jsx_element(&mut self, _: &oxc_ast::ast::JSXElement<'a>) {
            self.0 = true;
        }
        fn visit_jsx_fragment(&mut self, _: &oxc_ast::ast::JSXFragment<'a>) {
            self.0 = true;
        }
    }
    let allocator = oxc_allocator::Allocator::default();
    let document = solid_kernel::Document::new(&input.source, &input.filename);
    let Ok(module) = solid_syntax::parse(&allocator, &document) else {
        return false;
    };
    let mut find = Find(false);
    oxc_ast_visit::Visit::visit_program(&mut find, &module.program);
    find.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Legacy compiles it; the rebuild met this first.
    Fallback(&'static str),
    /// The rebuild compiles it, and emits templates.
    Templates,
    /// The rebuild compiles it, and emits component calls but no template.
    Components,
    /// The rebuild compiles it without a template: no JSX, an import-source skip, or the
    /// compile error legacy reports.
    NoTemplates,
}

pub(crate) fn run(exports: &Exports, task: &Task, input: &Input) -> Outcome {
    let code = input.source.clone();
    match &task.kind {
        TaskKind::Transform(adjust) => {
            let mut options = TransformOptions {
                filename: filename(input),
                ..Default::default()
            };
            adjust(&mut options);
            outcome_of((exports.transform)(code, Some(options)))
        }
        TaskKind::Lazy { source_map } => outcome_of((exports.lazy)(
            code,
            Some(TransformLazyOptions {
                filename: filename(input),
                source_map: Some(*source_map),
            }),
        )),
        TaskKind::Refresh(adjust) => {
            let mut options = TransformRefreshOptions {
                filename: filename(input),
                jsx: Some(false),
                ..Default::default()
            };
            adjust(&mut options);
            outcome_of((exports.refresh)(code, Some(options)))
        }
        TaskKind::Directives(adjust) => {
            let mut options = TransformDirectivesOptions {
                filename: filename(input),
                root: Some("/".into()),
                ..Default::default()
            };
            adjust(&mut options);
            match (exports.directives)(code, Some(options)) {
                Ok(out) => {
                    let functions: Vec<String> = out
                        .functions
                        .iter()
                        .map(|f| format!("{}|{}|{}", f.id, f.name, f.exports.join(",")))
                        .collect();
                    Outcome {
                        code: out.code,
                        map: out.map,
                        meta: Some(format!("valid={} {}", out.valid, functions.join(";"))),
                        ..Outcome::default()
                    }
                }
                Err(error) => Outcome {
                    error: Some(error.reason.clone()),
                    ..Outcome::default()
                },
            }
        }
        TaskKind::SourceNames(adjust) => {
            let mut options = TransformSourceNamesOptions {
                filename: filename(input),
                root: Some("/".into()),
                ..Default::default()
            };
            adjust(&mut options);
            outcome_of((exports.source_names)(code, Some(options)))
        }
        TaskKind::TsrxProjection => {
            let options = solid_tsrx_typecheck::TsrxTypecheckProjectionOptions {
                filename: filename(input),
            };
            match solid_tsrx_typecheck::project_tsrx_for_typecheck(&code, &options) {
                Ok(out) => Outcome {
                    meta: Some(format!("{:?} {:?}", out.mappings, out.embedded_regions)),
                    code: out.code,
                    map: Some(out.source_map),
                    css: Some(out.css),
                    css_hash: out.css_hash,
                    ..Outcome::default()
                },
                Err(error) => Outcome {
                    error: Some(error.to_string()),
                    ..Outcome::default()
                },
            }
        }
        TaskKind::ViteChain { ssr } => vite_chain(exports, input, *ssr),
    }
}

fn vite_chain(exports: &Exports, input: &Input, ssr: bool) -> Outcome {
    let (code, mut maps) = match vite_passes(exports, input, ssr) {
        Ok(passed) => passed,
        Err(error) => {
            return Outcome {
                error: Some(error),
                ..Outcome::default()
            };
        }
    };
    let jsx = (exports.transform)(code, Some(vite_transform_options(input, ssr)));
    let mut outcome = outcome_of(jsx);
    if let Some(map) = outcome.map.take() {
        maps.push(map);
    }
    outcome.map = Some(maps.join("\n"));
    outcome
}

/// Whether the rebuild refuses the module the Vite chain hands `transform` (the host then
/// compiles it with legacy). `false` when an earlier pass fails.
pub fn vite_chain_refused(input: &Input, ssr: bool) -> bool {
    let Ok((code, _)) = vite_passes(&REBUILT, input, ssr) else {
        return false;
    };
    solidjs_compiler::rebuilt::transform_or_reason(&code, Some(&vite_transform_options(input, ssr)))
        .is_err()
}

/// `transform`'s options in the Vite chain.
fn vite_transform_options(input: &Input, ssr: bool) -> TransformOptions {
    TransformOptions {
        filename: filename(input),
        generate: Some(if ssr { "ssr" } else { "dom" }.into()),
        hydratable: Some(true),
        dev: Some(!ssr),
        source_map: Some(true),
        ..Default::default()
    }
}

/// The chain's passes before `transform`: lazy, then refresh on the client. The code they leave
/// and their maps, or the first error.
fn vite_passes(
    exports: &Exports,
    input: &Input,
    ssr: bool,
) -> Result<(String, Vec<String>), String> {
    let mut maps = Vec::new();
    let lazy = (exports.lazy)(
        input.source.clone(),
        Some(TransformLazyOptions {
            filename: filename(input),
            source_map: Some(true),
        }),
    )
    .map_err(|error| format!("lazy: {}", error.reason))?;
    maps.push(lazy.map.unwrap_or_default());
    let mut code = lazy.code;
    if !ssr {
        let refresh = (exports.refresh)(code, Some(vite_refresh_options(input)))
            .map_err(|error| format!("refresh: {}", error.reason))?;
        maps.push(refresh.map.unwrap_or_default());
        code = refresh.code;
    }
    Ok((code, maps))
}

/// `transformRefresh` on the source itself, with the Vite chain's options.
pub fn refresh_source(input: &Input) -> Outcome {
    outcome_of((REBUILT.refresh)(
        input.source.clone(),
        Some(vite_refresh_options(input)),
    ))
}

fn vite_refresh_options(input: &Input) -> TransformRefreshOptions {
    TransformRefreshOptions {
        filename: filename(input),
        bundler: Some("vite".into()),
        fix_render: Some(true),
        jsx: Some(false),
        import_source: Some("solid-js/refresh".into()),
        source_map: Some(true),
        ..Default::default()
    }
}

/// The Vite chain in one `transform` call (`passes`), through the export as the host routes it.
pub fn vite_one_call(input: &Input, ssr: bool) -> Outcome {
    let mut options = vite_transform_options(input, ssr);
    options.passes = Some(TransformPassesOption {
        lazy: Some(true),
        refresh: (!ssr).then(|| RefreshPassOption {
            bundler: Some("vite".into()),
            fix_render: Some(true),
            import_source: Some("solid-js/refresh".into()),
            granular: None,
        }),
    });
    outcome_of(solidjs_compiler::transform(
        input.source.clone(),
        Some(options),
    ))
}

/// [`vite_chain`] on the rebuild, its maps composed into one as the bundler composes them: what
/// [`vite_one_call`] has to equal.
pub struct Chained {
    /// A pass's error without the pass name the chain prefixes.
    pub outcome: Outcome,
    /// The code the passes handed `transform`.
    pub passed: String,
    /// The passes' own map (`passed` to the source), when they changed the code.
    pub passes_map: Option<String>,
}

pub fn vite_chain_composed(input: &Input, ssr: bool) -> Chained {
    let (code, maps) = match vite_passes(&REBUILT, input, ssr) {
        Ok(passed) => passed,
        Err(error) => {
            let error = error
                .split_once(": ")
                .map_or(error.clone(), |(_, message)| message.to_owned());
            return Chained {
                outcome: Outcome {
                    error: Some(error),
                    ..Outcome::default()
                },
                passed: String::new(),
                passes_map: None,
            };
        }
    };
    // A pass that changed nothing returns its input without a map.
    let compose = |maps: &mut dyn Iterator<Item = String>| {
        maps.fold(None, |composed: Option<String>, map| {
            Some(match composed {
                None => map,
                Some(inner) => {
                    solid_compile::compose_maps(&map, &inner).expect("the passes print valid maps")
                }
            })
        })
    };
    let maps: Vec<String> = maps.into_iter().filter(|map| !map.is_empty()).collect();
    let passes_map = compose(&mut maps.iter().cloned());
    let mut outcome = outcome_of((REBUILT.transform)(
        code.clone(),
        Some(vite_transform_options(input, ssr)),
    ));
    // An error has no map.
    if outcome.error.is_none() {
        let last = outcome.map.take();
        outcome.map = compose(&mut maps.into_iter().chain(last));
    }
    Chained {
        outcome,
        passed: code,
        passes_map,
    }
}
