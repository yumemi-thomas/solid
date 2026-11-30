//! The pipeline: parse once, compute the facts every pass needs on the untouched tree, run the
//! passes in order on that one tree, and print once.
//!
//! Each public function is one of the compiler's entry points, as a choice of passes.

use oxc_allocator::Allocator;
pub use solid_emit_dom::{DomOptions, DynamicOptions, UniversalOptions};
pub use solid_emit_ssr::SsrOptions;
pub use solid_kernel::location;
pub use solid_kernel::{Diagnostic, Severity, compose_maps};
use solid_kernel::{Diagnostics, Document, SourceType};
pub use solid_passes::Bundler;
pub use solid_passes::Generate;
use solid_passes::{Jsx, Lazy, Pass, PassCx, Refresh, RuntimeImport, ServerFns, SourceNames};
pub use solid_passes::{ServerFunction, ServerFunctions};
use solid_plan::PlanOptions;
pub use solid_plan::Unsupported;
use solid_semantic::{CollectAt, Needs, Options, ServerOptions};
pub use solid_syntax::Module;

pub struct Output {
    pub code: String,
    pub map: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
    /// What `transformDirectives` extracted; empty for the other entry points.
    pub server_functions: ServerFunctions,
    /// A TSRX module's scoped styles; `None` for every other input.
    pub css: Option<Stylesheet>,
}

/// The scoped CSS a TSRX module extracts from its `<style>` elements. A TSRX module without one
/// still has a stylesheet, with empty `css` and no `hash`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stylesheet {
    /// Every stylesheet of the module, joined.
    pub css: String,
    /// The scope classes, joined with spaces; `None` without a `<style>`.
    pub hash: Option<String>,
}

impl Output {
    /// The input, unparsed.
    fn source(source: &str) -> Self {
        Self {
            code: source.to_owned(),
            map: None,
            diagnostics: Vec::new(),
            server_functions: ServerFunctions::default(),
            css: None,
        }
    }
}

/// What to return when no pass changed anything.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WhenUnchanged {
    /// The input, unprinted and without a map.
    ReturnSource,
}

struct Run<'p> {
    passes: &'p [&'p dyn Pass],
    analysis: Options<'p>,
    source_type: SourceType,
    source_map: bool,
    when_unchanged: WhenUnchanged,
}

fn run(source: &str, path: &str, run: Run<'_>) -> Result<Output, Diagnostic> {
    let allocator = Allocator::default();
    let document = Document::new(source, path);
    let mut module = solid_syntax::parse_as(&allocator, &document, run.source_type)?;
    let needs = run
        .passes
        .iter()
        .fold(Needs::default(), |needs, pass| needs | pass.needs());
    let facts = solid_semantic::analyze(&module, needs, &run.analysis);
    let mut diagnostics = Diagnostics::default();
    let mut cx = PassCx::new(&allocator, &facts, &mut diagnostics);
    for pass in run.passes {
        pass.run(&mut module, &mut cx);
        if cx.diagnostics.has_errors() {
            break;
        }
    }
    let changed = cx.changed();
    let server_functions = std::mem::take(&mut cx.server_functions);
    if let Some(error) = diagnostics
        .iter()
        .find(|d| d.severity == solid_kernel::Severity::Error)
    {
        return Err(error.clone());
    }
    if !changed && run.when_unchanged == WhenUnchanged::ReturnSource {
        return Ok(Output {
            code: source.to_owned(),
            map: None,
            diagnostics: diagnostics.into_vec(),
            server_functions,
            css: None,
        });
    }
    let printed = solid_kernel::print(
        &allocator,
        &mut module.program,
        run.source_map.then_some(path),
    );
    Ok(Output {
        code: printed.code,
        map: printed.map,
        diagnostics: diagnostics.into_vec(),
        server_functions,
        css: None,
    })
}

pub struct LazyOptions<'o> {
    /// Without a filename there is no module to resolve against, and the input is returned.
    pub filename: Option<&'o str>,
    pub source_map: bool,
}

/// The `lazy()` module-URL pass on its own (`transformLazy`).
pub fn transform_lazy(source: &str, options: &LazyOptions<'_>) -> Result<Output, Diagnostic> {
    let Some(filename) = options.filename else {
        return Ok(Output::source(source));
    };
    run(
        source,
        filename,
        Run {
            passes: &[&Lazy],
            analysis: Options::default(),
            source_type: solid_syntax::lenient_source_type(filename),
            source_map: options.source_map,
            when_unchanged: WhenUnchanged::ReturnSource,
        },
    )
}

pub struct RefreshOptions<'o> {
    /// Names the module in `location` metadata (relative to the working directory) and the
    /// source map; without one there are no locations.
    pub filename: Option<&'o str>,
    pub bundler: Bundler,
    pub fix_render: bool,
    pub granular: bool,
    /// The runtime module, `solid-refresh` by default (`solid-js/refresh` ships the same ABI).
    pub import_source: Option<&'o str>,
    pub source_map: bool,
}

/// The refresh pass's settings, shared by `transformRefresh` and `transform`'s `passes`.
#[derive(Clone, Copy)]
pub struct RefreshPass<'o> {
    pub bundler: Bundler,
    pub fix_render: bool,
    pub granular: bool,
    /// The runtime module, `solid-refresh` by default (`solid-js/refresh` ships the same ABI).
    pub import_source: Option<&'o str>,
}

impl RefreshPass<'_> {
    fn pass(&self, filename: Option<&str>) -> Refresh {
        Refresh {
            bundler: self.bundler,
            fix_render: self.fix_render,
            granular: self.granular,
            location_base: filename
                .map(|filename| solid_kernel::location::relative_path(None, filename)),
            import_source: self.import_source.unwrap_or("solid-refresh").to_owned(),
        }
    }
}

/// The solid-refresh HMR pass on its own (`transformRefresh`).
pub fn transform_refresh(source: &str, options: &RefreshOptions<'_>) -> Result<Output, Diagnostic> {
    let refresh = RefreshPass {
        bundler: options.bundler,
        fix_render: options.fix_render,
        granular: options.granular,
        import_source: options.import_source,
    }
    .pass(options.filename);
    let path = options.filename.unwrap_or("module.tsx");
    run(
        source,
        path,
        Run {
            passes: &[&refresh],
            analysis: Options {
                refresh: refresh.analysis(),
                ..Options::default()
            },
            source_type: solid_syntax::lenient_source_type(path),
            source_map: options.source_map,
            when_unchanged: WhenUnchanged::ReturnSource,
        },
    )
}

pub struct SourceNamesOptions<'o> {
    /// Decides the dialect and names the file in `loc` and in the map. Without one, no `loc`.
    pub filename: Option<&'o str>,
    /// Write each call's `loc` after its `name`.
    pub locations: bool,
    /// The directory `loc` paths are relative to; the working directory when `None`.
    pub root: Option<&'o str>,
    pub source_map: bool,
}

/// The reactive-primitive naming pass on its own (`transformSourceNames`).
pub fn transform_source_names(
    source: &str,
    options: &SourceNamesOptions<'_>,
) -> Result<Output, Diagnostic> {
    // Nothing can import a primitive: return the input without parsing it.
    if !solid_semantic::source_names::PRIMITIVE_SOURCES
        .iter()
        .any(|module| source.contains(module))
    {
        return Ok(Output::source(source));
    }
    let location_base = options
        .filename
        .filter(|_| options.locations)
        .map(|filename| solid_kernel::location::relative_path(options.root, filename));
    let path = options.filename.unwrap_or("input.tsx");
    run(
        source,
        path,
        Run {
            passes: &[&SourceNames {
                location_base: location_base.as_deref(),
            }],
            source_type: solid_syntax::lenient_source_type(path),
            source_map: options.source_map,
            when_unchanged: WhenUnchanged::ReturnSource,
            analysis: Options::default(),
        },
    )
}

/// The server-function runtime, unless an integration points the imports elsewhere.
const SERVER_RUNTIME: &str = "@solidjs/web/server-functions";

/// A runtime import override: `{ kind: "named" | "default", name, source }`.
pub struct ImportOption<'o> {
    pub default: bool,
    pub name: Option<&'o str>,
    pub source: &'o str,
}

pub struct DirectivesOptions<'o> {
    /// Required: function ids hash the file's path.
    pub filename: Option<&'o str>,
    /// Ids hash the path relative to it, so client and server builds of one checkout agree.
    pub root: Option<&'o str>,
    /// The client build replaces server functions with references; the server registers them.
    pub client: bool,
    /// Pass each function's name to the runtime, for devtools.
    pub dev: bool,
    /// `use server` by default.
    pub directive: Option<&'o str>,
    pub source_map: bool,
    /// `registerServerReference`, used on the server.
    pub register: Option<ImportOption<'o>>,
    /// `createServerReference`, used on both sides.
    pub create: Option<ImportOption<'o>>,
}

fn runtime_import<'o>(option: Option<&ImportOption<'o>>, name: &'o str) -> RuntimeImport<'o> {
    match option {
        Some(option) => RuntimeImport {
            default: option.default,
            name: option.name.unwrap_or(name),
            source: option.source,
        },
        None => RuntimeImport {
            default: false,
            name,
            source: SERVER_RUNTIME,
        },
    }
}

/// The `"use server"` pass on its own (`transformDirectives`): extraction, then, on the client,
/// removal of what only the extracted functions used.
pub fn transform_directives(
    source: &str,
    options: &DirectivesOptions<'_>,
) -> Result<Output, Diagnostic> {
    let Some(filename) = options.filename else {
        return Err(Diagnostic::error(
            "solid/configuration",
            solid_kernel::Span::default(),
            "transformDirectives requires a `filename` option (function IDs hash the file path)",
        ));
    };
    let directive = options.directive.unwrap_or("use server");
    let relative = solid_kernel::location::relative_path(options.root, filename);
    let pass = ServerFns {
        filename,
        directive,
        client: options.client,
        dev: options.dev,
        hash: format!("{:x}", solid_kernel::hash::xxhash32(relative.as_bytes(), 0)),
        register: runtime_import(options.register.as_ref(), "registerServerReference"),
        create: runtime_import(options.create.as_ref(), "createServerReference"),
    };
    // Only the runtime's own `broadcast` is checked: the default module, or the one an
    // integration points the imports at.
    let runtime_sources: Vec<&str> = std::iter::once(SERVER_RUNTIME)
        .chain(options.register.iter().map(|option| option.source))
        .chain(options.create.iter().map(|option| option.source))
        .collect();
    run(
        source,
        filename,
        Run {
            passes: &[&pass],
            analysis: Options {
                server: ServerOptions {
                    directive,
                    client: options.client,
                    runtime_sources: &runtime_sources,
                },
                ..Options::default()
            },
            source_type: solid_syntax::lenient_source_type(filename),
            source_map: options.source_map,
            when_unchanged: WhenUnchanged::ReturnSource,
        },
    )
}

pub struct TransformOptions<'o> {
    pub filename: Option<&'o str>,
    /// Compile only modules whose comments declare `@jsxImportSource <source>`; others are
    /// returned as written.
    pub require_import_source: Option<&'o str>,
    /// Route the file through the TSRX frontend (the `syntax` option, or a `.tsrx` name).
    pub tsrx: bool,
    pub source_map: bool,
    /// The comment that marks an expression static (`@static`).
    pub static_marker: &'o str,
    /// The components imported from the runtime unless a binding shadows them (`builtIns`).
    pub built_ins: &'o [String],
    /// Rewrite `<Show>` before the transform (`lowerShow`; it takes effect with
    /// `wrapConditionals` and a memo wrapper).
    pub lower_show: bool,
    /// The output mode and its options.
    pub generate: Generate<'o>,
    /// The passes to run before the JSX pass, on the same tree (`passes`).
    pub passes: Passes<'o>,
}

/// What `transform` runs before the JSX pass: what `transformLazy` and `transformRefresh` would
/// have done to the module, on the tree the JSX pass then lowers. One parse and one print.
#[derive(Clone, Copy, Default)]
pub struct Passes<'o> {
    /// The `lazy()` module-URL pass (nothing without a `filename`, as `transformLazy`).
    pub lazy: bool,
    pub refresh: Option<RefreshPass<'o>>,
}

impl Passes<'_> {
    fn any(&self) -> bool {
        self.lazy || self.refresh.is_some()
    }
}

/// The control-flow components imported from the runtime by default (`builtIns`).
pub const DEFAULT_BUILT_INS: [&str; 10] = [
    "For", "Show", "Switch", "Match", "Loading", "Reveal", "Portal", "Repeat", "Dynamic", "Errored",
];

pub fn default_built_ins() -> Vec<String> {
    DEFAULT_BUILT_INS
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

/// A module the rebuild stopped on: compiled some other way, or an internal compile error when
/// an invariant broke.
fn refused(unsupported: Unsupported) -> Result<Transformed, Diagnostic> {
    match unsupported.internal_error() {
        Some(error) => Err(error),
        None => Ok(Transformed::Unsupported(unsupported)),
    }
}

/// What the rebuilt JSX transform makes of a module.
pub enum Transformed {
    Output(Output),
    /// The module holds something the rebuild does not implement yet.
    Unsupported(Unsupported),
}

/// The JSX transform (`transform` with `generate: "dom"`, `"ssr"`, `"universal"` or `"dynamic"`), for the modules the
/// rebuild implements. A parse error is the compile error the parser reports, and an unknown
/// extension is a configuration error (`solid/configuration`).
pub fn transform(source: &str, options: &TransformOptions<'_>) -> Result<Transformed, Diagnostic> {
    let configuration = |message: &str| {
        Err(Diagnostic::error(
            "solid/configuration",
            solid_kernel::Span::default(),
            message,
        ))
    };
    if options.tsrx {
        // `transformLazy` and `transformRefresh` do not read TSRX.
        if options.passes.any() {
            return configuration("`passes` do not apply to TSRX sources");
        }
        #[cfg(feature = "tsrx")]
        return transform_tsrx(source, options);
        #[cfg(not(feature = "tsrx"))]
        return configuration(
            "TSRX sources require a @solidjs/compiler build with the `tsrx` feature",
        );
    }
    let path = options.filename.unwrap_or("");
    let source_type = solid_syntax::source_type(path)?;
    let allocator = Allocator::default();
    let document = Document::new(source, path);
    let module = solid_syntax::parse_as(&allocator, &document, source_type)?;
    transform_module(&allocator, module, options)
}

/// The message of the error for a `generate` mode `transform` does not implement.
pub const UNKNOWN_GENERATE: &str =
    "The @solidjs/compiler backend implements DOM, SSR, universal, and dynamic modes only";

/// `transform` with a `generate` mode it does not implement: the module's extension or parse
/// error first, then the module as written when `require_import_source` skips it, then
/// [`UNKNOWN_GENERATE`] (`solid/configuration`). A TSRX module (`tsrx`) is not parsed: the error
/// is the mode's.
pub fn transform_unknown_generate(
    source: &str,
    filename: Option<&str>,
    tsrx: bool,
    require_import_source: Option<&str>,
) -> Result<Output, Diagnostic> {
    let unknown = || {
        Diagnostic::error(
            "solid/configuration",
            solid_kernel::Span::default(),
            UNKNOWN_GENERATE,
        )
    };
    if tsrx {
        return Err(unknown());
    }
    let path = filename.unwrap_or("");
    let source_type = solid_syntax::source_type(path)?;
    let allocator = Allocator::default();
    let document = Document::new(source, path);
    let module = solid_syntax::parse_as(&allocator, &document, source_type)?;
    if let Some(required) = require_import_source
        && !module.has_jsx_import_source(required)
    {
        return Ok(Output::source(source));
    }
    Err(unknown())
}

/// A TSRX module, lowered by the TSRX frontend. The frontend's errors are legacy's. The tree
/// keeps its authored spans with or without a source map (only generated nodes' empty spans are
/// cleared), so comments, static markers, `loc` and error positions do not depend on
/// `sourceMap`.
#[cfg(feature = "tsrx")]
fn transform_tsrx(source: &str, options: &TransformOptions<'_>) -> Result<Transformed, Diagnostic> {
    let allocator = Allocator::default();
    let lowered = solid_syntax::tsrx::lower(&allocator, source, options.filename)?;
    let module = lowered.module;
    // TSRX reports its stylesheet, empty without a `<style>`, on every output (the
    // `requireImportSource` skip included).
    Ok(match transform_module(&allocator, module, options)? {
        Transformed::Output(mut output) => {
            output.css = Some(Stylesheet {
                css: lowered.css,
                hash: lowered.css_hash,
            });
            Transformed::Output(output)
        }
        unsupported => unsupported,
    })
}

/// The JSX transform of a parsed module, whatever built its tree: nothing downstream reads a
/// span to find a node, so a generated node may carry an empty one.
pub fn transform_module<'a>(
    allocator: &'a Allocator,
    mut module: Module<'a>,
    options: &TransformOptions<'_>,
) -> Result<Transformed, Diagnostic> {
    // As `transformLazy`: without a filename there is nothing to resolve against.
    let lazy = (options.passes.lazy && options.filename.is_some()).then_some(Lazy);
    let refresh = options
        .passes
        .refresh
        .map(|refresh| refresh.pass(options.filename));
    let skipped = options
        .require_import_source
        .is_some_and(|required| !module.has_jsx_import_source(required));
    // Refresh hoists and wraps component declarations, and the JSX facts are positional (what
    // legacy has learned when it reaches a root): the JSX pass analyzes the tree refresh left.
    // Lazy only appends arguments, which no JSX fact reads, so without refresh it shares the
    // JSX pass's analysis of the untouched tree.
    let mut before: Vec<&dyn Pass> = Vec::with_capacity(2);
    if refresh.is_some() || skipped {
        before.extend(lazy.as_ref().map(|lazy| lazy as &dyn Pass));
        before.extend(refresh.as_ref().map(|refresh| refresh as &dyn Pass));
    }
    let with_jsx = lazy.as_ref().filter(|_| before.is_empty());
    let passed = run_passes(allocator, &mut module, &before, refresh.as_ref())?;
    if skipped {
        if !passed {
            return Ok(Transformed::Output(Output::source(module.source())));
        }
        // What the passes left, as their own export would print it.
        let printed = solid_kernel::print(
            allocator,
            &mut module.program,
            options
                .source_map
                .then_some(options.filename.unwrap_or("module.tsx")),
        );
        return Ok(Transformed::Output(Output {
            code: printed.code,
            map: printed.map,
            diagnostics: Vec::new(),
            server_functions: ServerFunctions::default(),
            css: None,
        }));
    }
    // The mode's options the plan reads, and when the transform learns a statement's bindings:
    // the DOM and universal after the statement, SSR before it.
    let (wrap_conditionals, memo_wrapper, module_name, collect_at) = match &options.generate {
        Generate::Dom(dom) => (
            dom.wrap_conditionals,
            dom.memo_wrapper,
            dom.module_name,
            CollectAt::StatementEnd,
        ),
        Generate::Ssr(ssr) => (
            ssr.wrap_conditionals,
            ssr.memo_wrapper,
            ssr.module_name,
            CollectAt::StatementStart,
        ),
        Generate::Universal(universal) => (
            universal.wrap_conditionals,
            universal.memo_wrapper,
            universal.module_name,
            CollectAt::StatementEnd,
        ),
        Generate::Dynamic(dynamic) => (
            dynamic.dom.wrap_conditionals,
            dynamic.dom.memo_wrapper,
            dynamic.module_name,
            CollectAt::StatementEnd,
        ),
    };
    let plan_options = PlanOptions {
        wrap_conditionals,
        built_ins: options.built_ins,
        lower_show: (options.lower_show && wrap_conditionals && memo_wrapper.is_some())
            .then_some(module_name),
        universal: matches!(
            options.generate,
            Generate::Universal(_) | Generate::Dynamic(_)
        ),
        memo_wrapper: memo_wrapper.is_some(),
        dom_elements: match &options.generate {
            Generate::Dynamic(dynamic) => Some(dynamic.elements),
            Generate::Dom(_) | Generate::Ssr(_) | Generate::Universal(_) => None,
        },
    };
    // `a=<b />` means `a={<b />}`.
    solid_syntax::normalize_jsx_attribute_values(allocator, &mut module.program);
    // Refuse before analysis what the plan would refuse on syntax alone, and fail on what is
    // not JavaScript.
    match solid_plan::precheck(&module, &plan_options) {
        Ok(_) => {}
        Err(solid_plan::Rejected::Unsupported(unsupported)) => return refused(unsupported),
        Err(solid_plan::Rejected::Error(error)) => return Err(error),
    }
    let jsx = Jsx {
        generate: match &options.generate {
            Generate::Dom(dom) => Generate::Dom(DomOptions { ..*dom }),
            Generate::Ssr(ssr) => Generate::Ssr(SsrOptions { ..*ssr }),
            Generate::Universal(universal) => Generate::Universal(*universal),
            Generate::Dynamic(dynamic) => Generate::Dynamic(DynamicOptions {
                dom: DomOptions { ..dynamic.dom },
                ..*dynamic
            }),
        },
    };
    let built_ins: Vec<&str> = options.built_ins.iter().map(String::as_str).collect();
    let analysis = Options {
        static_marker: options.static_marker,
        collect_at,
        built_ins: &built_ins,
        lower_show: plan_options.lower_show,
        ..Options::default()
    };
    let needs = with_jsx.map_or(jsx.needs(), |lazy| jsx.needs() | lazy.needs());
    let facts = solid_semantic::analyze(&module, needs, &analysis);
    let plans = match solid_plan::build(&module, &facts, &plan_options) {
        Ok(plans) => plans,
        Err(unsupported) => return refused(unsupported),
    };
    let mut diagnostics = Diagnostics::default();
    let mut cx = PassCx::new(allocator, &facts, &mut diagnostics).with_plans(&plans);
    if let Some(lazy) = with_jsx {
        lazy.run(&mut module, &mut cx);
    }
    jsx.run(&mut module, &mut cx);
    if let Some(unsupported) = cx.unsupported.take() {
        return refused(unsupported);
    }
    if let Some(error) = diagnostics
        .iter()
        .find(|d| d.severity == solid_kernel::Severity::Error)
    {
        return Err(error.clone());
    }
    let map_path = options.filename.unwrap_or(if module.is_tsrx() {
        "input.tsrx"
    } else {
        "input.jsx"
    });
    let printed = solid_kernel::print(
        allocator,
        &mut module.program,
        options.source_map.then_some(map_path),
    );
    Ok(Transformed::Output(Output {
        code: printed.code,
        map: printed.map,
        diagnostics: diagnostics.into_vec(),
        server_functions: ServerFunctions::default(),
        css: None,
    }))
}

/// Runs `passes` on the parsed module, on facts of the untouched tree; whether they changed it.
fn run_passes<'a>(
    allocator: &'a Allocator,
    module: &mut Module<'a>,
    passes: &[&dyn Pass],
    refresh: Option<&Refresh>,
) -> Result<bool, Diagnostic> {
    if passes.is_empty() {
        return Ok(false);
    }
    let needs = passes
        .iter()
        .fold(Needs::default(), |needs, pass| needs | pass.needs());
    let analysis = Options {
        refresh: refresh.map(Refresh::analysis).unwrap_or_default(),
        ..Options::default()
    };
    let facts = solid_semantic::analyze(module, needs, &analysis);
    let mut diagnostics = Diagnostics::default();
    let mut cx = PassCx::new(allocator, &facts, &mut diagnostics);
    for pass in passes {
        pass.run(module, &mut cx);
    }
    let changed = cx.changed();
    if let Some(error) = diagnostics.iter().find(|d| d.severity == Severity::Error) {
        return Err(error.clone());
    }
    Ok(changed)
}
