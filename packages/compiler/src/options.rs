//! The napi option and result types of the `transform*` exports. `index.js` validates and
//! normalizes the options JavaScript passes before they reach these types; `types.d.ts` is the
//! public contract. `rebuilt.rs` and `legacy.rs` turn them into each compiler's own options.

use napi::Either;
use napi_derive::napi;

#[napi(object)]
#[derive(Default)]
pub struct RendererOption {
    pub name: String,
    pub module_name: Option<String>,
    pub elements: Vec<String>,
}

/// The object form of `sourceNames`: which kinds of source name to carry
/// into output. Babel's `SourceNamesConfig`.
#[napi(object)]
#[derive(Default, Clone)]
pub struct SourceNamesOption {
    /// Component owner labels: the tag as written, as `createComponent`'s
    /// third argument.
    pub components: Option<bool>,
    /// Binding effect labels: the element and attribute (or hole) each
    /// compiled effect writes.
    pub bindings: Option<bool>,
    /// Source locations (`file:line:col`, relative to `root`) beside each
    /// emitted name: `createComponent`'s fourth argument, `loc` after
    /// `name` in a binding's options. Only where the name is emitted, and
    /// only with a `filename`.
    pub locations: Option<bool>,
}

#[napi(object)]
#[derive(Default)]
pub struct TransformOptions {
    pub filename: Option<String>,
    /// Project root the `sourceNames.locations` paths are made relative to.
    /// Defaults to the working directory, like `transformDirectives`'s
    /// `root`.
    pub root: Option<String>,
    /// Source syntax routing, matching `@solidjs/babel-plugin`'s `syntax`:
    /// `"auto"` (default) compiles `.tsrx` filenames with the TSRX frontend,
    /// `"jsx"` never does, `"tsrx"` forces TSRX for every file.
    pub syntax: Option<String>,
    /// Runtime module compiled output imports helpers from.
    /// Default `"@solidjs/web"`.
    pub module_name: Option<String>,
    pub generate: Option<String>,
    pub hydratable: Option<bool>,
    pub dev: Option<bool>,
    /// Babel's `sourceNames`: names as written in source, carried into output
    /// so the dev and observe runtimes can label the reactive graph after
    /// minification. `components` emits the source tag name as a third
    /// `createComponent` argument (`createComponent(Home, props, "Home")`) —
    /// DOM and SSR output (SSR keeps the `createComponent` call it would
    /// otherwise inline to `Comp(props)`); not universal or dynamic.
    /// `bindings` names every compiled binding effect by what it writes
    /// (`span.textContent`, `div.class:active`, a hole `div.children`, a
    /// spread `div.spread`) through an options argument on
    /// `effect`/`insert`/`spread`; DOM output only. `locations` adds the
    /// source position (`src/App.tsx:12:5`, `filename` relative to `root`)
    /// beside each emitted name — a fourth `createComponent` argument, `loc`
    /// after `name` in a binding's options — so a console report can point
    /// at the line; nothing without a `filename`. The production runtimes
    /// ignore the names. Defaults to `dev`: unset, every kind is on in dev
    /// and off otherwise; `true`/`false` sets every kind; the object form
    /// picks, and each kind it leaves unspecified follows `dev`. Primitive
    /// names are not a kind here: they come from the standalone
    /// `transformSourceNames` pass the build tool runs on every module.
    pub source_names: Option<Either<bool, SourceNamesOption>>,
    pub source_map: Option<bool>,
    pub context_to_custom_elements: Option<bool>,
    pub delegate_events: Option<bool>,
    pub delegated_events: Option<Vec<String>>,
    pub omit_quotes: Option<bool>,
    pub omit_attribute_spacing: Option<bool>,
    pub inline_styles: Option<bool>,
    /// The reactive wrapper import name (Babel's `effectWrapper: string`).
    /// `false` or `""` disables wrapping; `true`/unset means the default
    /// `"effect"`.
    pub effect_wrapper: Option<Either<bool, String>>,
    pub wrap_conditionals: Option<bool>,
    /// Babel's `lowerShow` (default `!dev`): a `<Show>` that needs no
    /// component compiles to the ternary it renders.
    pub lower_show: Option<bool>,
    /// The memo wrapper import name (Babel's `memoWrapper: string`), with the
    /// same boolean shorthand as `effect_wrapper`. Default `"memo"`.
    pub memo_wrapper: Option<Either<bool, String>>,
    pub static_marker: Option<String>,
    /// Babel's `requireImportSource`: when set, only files carrying a
    /// `@jsxImportSource <value>` comment are transformed; other files are
    /// returned untouched.
    pub require_import_source: Option<String>,
    /// Babel's `validate` (default `true`): warn on template HTML that a
    /// browser would re-parse differently (implied end tags, foster
    /// parenting, nested `<a>`/`<form>`, …).
    pub validate: Option<bool>,
    pub omit_nested_closing_tags: Option<bool>,
    pub omit_last_closing_tag: Option<bool>,
    /// SSR-only (default `true`): a component's props literal with getters
    /// compiles to a module-level constructor with shared getters instead of
    /// an object literal — same own keys, order and descriptors, prototype
    /// `Object.prototype`; a getter is defined only for a read through its
    /// own object (#3511). `false` keeps the literal.
    pub hoist_props: Option<bool>,
    /// Component exports from `moduleName` that are auto-imported.
    /// Default `["For", "Show", "Switch", "Match", "Loading", "Reveal", "Portal", "Repeat", "Dynamic", "Errored"]`.
    pub built_ins: Option<Vec<String>>,
    pub renderers: Option<Vec<RendererOption>>,
    /// Passes to run before the JSX transform, on the same parse and print:
    /// what `transformLazy` and then `transformRefresh` (with this call's
    /// `filename` and `sourceMap`) would have done to the module.
    pub passes: Option<TransformPassesOption>,
}

/// `transform`'s `passes`: each one present runs, in the order lazy, refresh.
#[napi(object)]
#[derive(Default, Clone)]
pub struct TransformPassesOption {
    /// The `lazy()` module-URL pass (nothing without a `filename`).
    pub lazy: Option<bool>,
    /// The solid-refresh pass, with `transformRefresh`'s options (`jsx: false`).
    pub refresh: Option<RefreshPassOption>,
}

/// `transformRefresh`'s options other than `filename`, `sourceMap` and `jsx`, which `transform`
/// gives.
#[napi(object)]
#[derive(Default, Clone)]
pub struct RefreshPassOption {
    pub bundler: Option<String>,
    pub fix_render: Option<bool>,
    pub granular: Option<bool>,
    pub import_source: Option<String>,
}

#[napi(object)]
pub struct TransformResult {
    pub code: String,
    pub map: Option<String>,
    /// Extracted TSRX stylesheet output. Absent for ordinary JSX transforms.
    pub css: Option<String>,
    /// Space-separated TSRX scope hashes. Absent when no stylesheet was emitted.
    pub css_hash: Option<String>,
}

/// A runtime import override, mirroring the Babel plugin's
/// `ImportDefinition` (`kind: "named" | "default"`).
#[napi(object)]
#[derive(Default, Clone)]
pub struct DirectiveImportOption {
    pub kind: Option<String>,
    pub name: Option<String>,
    pub source: String,
}

#[napi(object)]
#[derive(Default, Clone)]
pub struct TransformDirectivesOptions {
    pub filename: Option<String>,
    /// Project root; function IDs hash the root-relative path so client and
    /// server builds of the same checkout agree on every ID without baking
    /// machine-specific absolute paths into the output.
    pub root: Option<String>,
    /// `"server"` keeps the module and registers extracted functions;
    /// `"client"` replaces them with reference proxies.
    pub mode: Option<String>,
    /// `"development"` passes the function name to the runtime for
    /// devtools; ids themselves are identical across envs.
    pub env: Option<String>,
    /// The directive text. Default `"use server"`.
    pub directive: Option<String>,
    pub source_map: Option<bool>,
    /// Runtime import for `registerServerReference` (server output).
    pub register: Option<DirectiveImportOption>,
    /// Runtime import for `createServerReference` (both outputs).
    pub create: Option<DirectiveImportOption>,
}

/// One extracted server function, for the bundler plugin's manifest.
#[napi(object)]
pub struct ServerFunctionMeta {
    /// The wire ID (`<name>-<hash>[-<ordinal>]`).
    pub id: String,
    /// The dotted binding path that names the function, such as
    /// `handlers.save`. `anonymous` when no enclosing binding applies.
    pub name: String,
    /// Export names bound to this function (module-level directives only;
    /// empty for function-level extractions).
    pub exports: Vec<String>,
}

#[napi(object)]
pub struct TransformDirectivesResult {
    pub code: String,
    pub map: Option<String>,
    /// Whether the pass transformed anything — mirrors the Babel
    /// implementation's `valid` flag; callers should keep the original
    /// module when false.
    pub valid: bool,
    pub functions: Vec<ServerFunctionMeta>,
}

#[napi(object)]
#[derive(Default, Clone)]
pub struct TransformLazyOptions {
    /// Mirrors the Babel plugin: without a filename the pass is a no-op
    /// (the placeholder is only useful to a bundler resolving relative to a
    /// module id).
    pub filename: Option<String>,
    pub source_map: Option<bool>,
}

#[napi(object)]
#[derive(Default, Clone)]
pub struct TransformRefreshOptions {
    /// Used for `location` metadata (cwd-relative, like the Babel plugin)
    /// and to pick the parser dialect. Without it no locations are emitted.
    pub filename: Option<String>,
    /// `"vite" | "standard"` (default `"standard"`) — the runtime modes
    /// `solid-js/refresh` knows: `import.meta.hot`, or the `module.hot` /
    /// `import.meta.webpackHot` shape (webpack, Rspack) the runtime probes
    /// itself.
    pub bundler: Option<String>,
    /// Wrap top-level `render()`/`hydrate()` calls (imported from
    /// `@solidjs/web`) with `hot.dispose` cleanup. Default `true`.
    pub fix_render: Option<bool>,
    /// Emit per-component `signature`/`dependencies` metadata for granular
    /// HMR. Default `true`.
    pub granular: Option<bool>,
    /// The Babel plugin's JSX-granularity mode. Only `false` is supported by
    /// the native port (vite-plugin-solid always passes `false`); validated
    /// in `index.js`.
    pub jsx: Option<bool>,
    /// Module the runtime helpers are imported from. Default
    /// `"solid-refresh"`; set to `"solid-js/refresh"` for the Solid core
    /// entry (same frozen ABI).
    pub import_source: Option<String>,
    pub source_map: Option<bool>,
}

#[napi(object)]
#[derive(Default, Clone)]
pub struct TransformSourceNamesOptions {
    /// Decides the source type (`.ts`, `.tsx`, `.js`, `.jsx`); TSX without
    /// one. Also the file the `loc` strings name: without one no `loc` is
    /// written.
    pub filename: Option<String>,
    /// Write `loc` (`src/store.ts:3:22`, the call's position) after `name`.
    /// Default `true`: the pass only ever runs for the dev and observe
    /// postures.
    pub locations: Option<bool>,
    /// Project root the `loc` paths are made relative to; the working
    /// directory when unset.
    pub root: Option<String>,
    pub source_map: Option<bool>,
}
