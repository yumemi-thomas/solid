//! The host-independent Rust API (see the README): [`compile`] and [`compile_program`] over the
//! compiler's pipeline (`solid_compile`), with owned options, output and errors that do not
//! expose the pipeline's types. The napi `transform` decodes its options into the same
//! [`CompileOptions`] (`rebuilt.rs`).
//!
//! # Stability
//!
//! This surface is **unstable**. The compiler is pre-1.0 and under active development; it carries
//! no semver commitment and may change shape in any release. Pin an exact revision when
//! embedding it. The Node `transform()` interface remains the supported public contract.

use std::fmt;

use oxc_allocator::Allocator;
use oxc_ast::ast::Program;

/// Output mode selected for JSX compilation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Generate {
    #[default]
    Dom,
    Ssr,
    Universal,
    Dynamic,
}

/// Source syntax selection, mirroring the Babel plugin's `syntax` option.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Syntax {
    /// Route `.tsrx` filenames through the TSRX frontend, everything else through standard JSX.
    #[default]
    Auto,
    /// Never use the TSRX frontend.
    Jsx,
    /// Force the TSRX frontend for every file.
    Tsrx,
}

/// A wrapper import setting.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum Wrapper {
    #[default]
    Default,
    Disabled,
    /// An import name; an empty one disables the wrapper.
    Name(String),
}

impl Wrapper {
    fn name<'a>(&'a self, default: &'a str) -> Option<&'a str> {
        match self {
            Wrapper::Default => Some(default),
            Wrapper::Disabled => None,
            Wrapper::Name(name) if name.is_empty() => None,
            Wrapper::Name(name) => Some(name),
        }
    }
}

/// A native renderer routed through dynamic mode.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Renderer {
    pub name: String,
    pub module_name: Option<String>,
    pub elements: Vec<String>,
}

/// Babel's `sourceNames`, resolved: which names as written in source the output carries so the
/// dev and observe runtimes can label the reactive graph after minification. Every kind is
/// explicit here (the `Default` is all off); the Node adapter resolves the public `sourceNames`
/// option against `dev`. The production runtimes ignore the names.
///
/// These are the JSX-level kinds only. Primitive names (`createSignal(0, { name: "count" })`)
/// come from the standalone `transformSourceNames` pass.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SourceNames {
    /// The tag as written, as `createComponent`'s third argument
    /// (`createComponent(Home, props, "Home")`). DOM and SSR output; not universal or dynamic.
    pub components: bool,
    /// Every compiled binding effect named by what it writes (`span.textContent`,
    /// `div.class:active`, a hole `div.children`, a spread `div.spread`) through an options
    /// argument on `effect`/`insert`/`spread`. DOM output only.
    pub bindings: bool,
    /// The source position beside each name the other kinds emit (`createComponent`'s fourth
    /// argument, `loc` after `name` in a binding's options) as `<path>:<line>:<column>`, the
    /// path relative to [`CompileOptions::root`] and the column 1-based. Only where the name is
    /// emitted, and only when [`CompileOptions::filename`] is set.
    pub locations: bool,
}

impl SourceNames {
    /// Every kind set to `enabled`.
    pub fn all(enabled: bool) -> Self {
        Self {
            components: enabled,
            bindings: enabled,
            locations: enabled,
        }
    }
}

/// JSX compiler options.
///
/// Defaults match `@solidjs/babel-plugin`: DOM generate, `@solidjs/web`, and the Solid
/// control-flow `builtIns`. The Node adapter applies the same values when those fields are
/// omitted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileOptions {
    pub filename: Option<String>,
    /// Project root `sourceNames.locations` paths are made relative to; the working directory
    /// when unset.
    pub root: Option<String>,
    /// Source syntax routing (Babel's `syntax`): `Auto` sends `.tsrx` filenames through the TSRX
    /// frontend (requires the `tsrx` feature).
    pub syntax: Syntax,
    pub module_name: String,
    pub generate: Generate,
    pub hydratable: bool,
    /// SSR-only: emit each component's props literal with getters as a module-level constructor
    /// with shared getters instead of an object literal. Same own keys, order, descriptors and
    /// prototype; a getter is defined only for a read through its own object (#3511). `false`
    /// keeps the literal everywhere.
    pub hoist_props: bool,
    pub dev: bool,
    /// Lower a `<Show>` that needs no component to the ternary it renders. The JavaScript
    /// surface defaults it to `!dev`: dev builds keep the component and its stale-read error.
    pub lower_show: bool,
    pub source_names: SourceNames,
    pub source_map: bool,
    pub context_to_custom_elements: bool,
    pub delegate_events: bool,
    pub delegated_events: Vec<String>,
    pub omit_quotes: bool,
    pub omit_attribute_spacing: bool,
    pub inline_styles: bool,
    pub effect_wrapper: Wrapper,
    pub wrap_conditionals: bool,
    pub memo_wrapper: Wrapper,
    pub static_marker: String,
    pub require_import_source: Option<String>,
    pub validate: bool,
    pub omit_nested_closing_tags: bool,
    pub omit_last_closing_tag: bool,
    pub built_ins: Vec<String>,
    pub renderers: Vec<Renderer>,
}

/// The runtime module compiled output imports from by default.
pub(crate) const DEFAULT_MODULE_NAME: &str = "@solidjs/web";

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            filename: None,
            root: None,
            syntax: Syntax::default(),
            module_name: DEFAULT_MODULE_NAME.into(),
            generate: Generate::Dom,
            hydratable: false,
            hoist_props: true,
            dev: false,
            lower_show: true,
            source_names: SourceNames::default(),
            source_map: false,
            context_to_custom_elements: true,
            delegate_events: true,
            delegated_events: Vec::new(),
            omit_quotes: true,
            omit_attribute_spacing: true,
            inline_styles: true,
            effect_wrapper: Wrapper::Default,
            wrap_conditionals: true,
            memo_wrapper: Wrapper::Default,
            static_marker: "@static".into(),
            require_import_source: None,
            validate: true,
            omit_nested_closing_tags: false,
            omit_last_closing_tag: true,
            built_ins: solid_compile::default_built_ins(),
            renderers: Vec::new(),
        }
    }
}

/// Owned compiler output.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileOutput {
    pub code: String,
    pub source_map: Option<String>,
    /// Extracted TSRX stylesheet output. `None` for the JSX route.
    pub css: Option<String>,
    /// Space-separated TSRX scope hashes, matching `@tsrx/core`.
    pub css_hash: Option<String>,
}

/// The stage at which compilation failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompileErrorKind {
    Parse,
    Configuration,
    Transform,
}

/// An owned compiler error.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileError {
    kind: CompileErrorKind,
    message: String,
}

impl CompileError {
    #[must_use]
    pub fn parse(message: impl Into<String>) -> Self {
        Self::new(CompileErrorKind::Parse, message)
    }

    #[must_use]
    pub fn configuration(message: impl Into<String>) -> Self {
        Self::new(CompileErrorKind::Configuration, message)
    }

    #[must_use]
    pub fn transform(message: impl Into<String>) -> Self {
        Self::new(CompileErrorKind::Transform, message)
    }

    #[must_use]
    pub fn kind(&self) -> CompileErrorKind {
        self.kind
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    fn new(kind: CompileErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl From<solid_compile::Diagnostic> for CompileError {
    /// A parse error (`solid/parse`) is [`CompileErrorKind::Parse`], an unknown extension or a
    /// missing feature (`solid/configuration`) [`CompileErrorKind::Configuration`], and every
    /// other compile error [`CompileErrorKind::Transform`].
    fn from(diagnostic: solid_compile::Diagnostic) -> Self {
        let kind = match diagnostic.code {
            "solid/parse" => CompileErrorKind::Parse,
            "solid/configuration" => CompileErrorKind::Configuration,
            _ => CompileErrorKind::Transform,
        };
        Self::new(kind, diagnostic.message)
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CompileError {}

/// Compile one JavaScript or TypeScript module containing JSX.
///
/// The source is borrowed for the duration of compilation; no Oxc allocator or AST node crosses
/// this interface.
pub fn compile(source: &str, options: &CompileOptions) -> Result<CompileOutput, CompileError> {
    require_module_name(options)?;
    let output = transform(source, options, solid_compile::Passes::default())?;
    Ok(owned(output))
}

/// Compile a Solid JSX program the caller has already built in `allocator`.
///
/// This is [`compile`] with the parse step split off, for frontends that produce an Oxc AST
/// themselves instead of source text: the program goes through the same back ends, selected by
/// [`CompileOptions::generate`], that a parsed module reaches. `program` must be allocated in
/// `allocator`, which the back ends also allocate their output nodes in.
///
/// `source` is the authored text the program's spans index, and must be the program's
/// [`Program::source_text`]. The back ends only read it through spans (comments, coverage
/// pragmas, source-map content), so a frontend that keeps authored spans on the nodes it carries
/// over and leaves the nodes it synthesizes unspanned (`SPAN`) gets source maps and diagnostics
/// on its own authored positions. The program is compiled as given: [`CompileOptions::syntax`]
/// is not consulted, and the output carries no stylesheet (`css` and `css_hash` are `None`).
///
/// Unlike [`compile`], an Oxc allocator and AST cross this interface, so the caller must build
/// against the same Oxc release as this crate.
pub fn compile_program<'a>(
    allocator: &'a Allocator,
    program: Program<'a>,
    source: &str,
    options: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    require_module_name(options)?;
    if program.source_text != source {
        return Err(CompileError::configuration(
            "compile_program requires `source` to be the program's `source_text`",
        ));
    }
    let module = solid_compile::Module::from_program(program);
    let output = with_transform_options(options, solid_compile::Passes::default(), |options| {
        solid_compile::transform_module(allocator, module, options)
    })?;
    Ok(owned(output))
}

fn require_module_name(options: &CompileOptions) -> Result<(), CompileError> {
    if options.module_name.is_empty() {
        return Err(CompileError::configuration(
            "JSX compilation requires a non-empty module name",
        ));
    }
    Ok(())
}

fn owned(output: solid_compile::Output) -> CompileOutput {
    let (css, css_hash) = match output.css {
        Some(stylesheet) => (Some(stylesheet.css), stylesheet.hash),
        None => (None, None),
    };
    CompileOutput {
        code: output.code,
        source_map: output.map,
        css,
        css_hash,
    }
}

/// Whether `options` route the module through the TSRX frontend.
pub(crate) fn is_tsrx(syntax: Syntax, filename: Option<&str>) -> bool {
    match syntax {
        Syntax::Tsrx => true,
        Syntax::Jsx => false,
        Syntax::Auto => filename.is_some_and(|name| name.ends_with(".tsrx")),
    }
}

/// The JSX transform with `passes` before it, as [`compile`] and the napi `transform` run it
/// (the latter accepts an empty `module_name`).
pub(crate) fn transform(
    source: &str,
    options: &CompileOptions,
    passes: solid_compile::Passes<'_>,
) -> Result<solid_compile::Output, solid_compile::Diagnostic> {
    with_transform_options(options, passes, |options| {
        solid_compile::transform(source, options)
    })
}

/// Calls `run` with the pipeline's options for `options`.
fn with_transform_options<R>(
    options: &CompileOptions,
    passes: solid_compile::Passes<'_>,
    run: impl FnOnce(&solid_compile::TransformOptions<'_>) -> R,
) -> R {
    let filename = options.filename.as_deref();
    let module_name = options.module_name.as_str();
    let location_base = filename
        .filter(|_| options.source_names.locations)
        .map(|filename| solid_compile::location::relative_path(options.root.as_deref(), filename));
    let memo_wrapper = options.memo_wrapper.name("memo");
    let effect_wrapper = options.effect_wrapper.name("effect");
    let dom = |module_name| solid_compile::DomOptions {
        module_name,
        hydratable: options.hydratable,
        context_to_custom_elements: options.context_to_custom_elements,
        omit_quotes: options.omit_quotes,
        omit_attribute_spacing: options.omit_attribute_spacing,
        inline_styles: options.inline_styles,
        omit_nested_closing_tags: options.omit_nested_closing_tags,
        omit_last_closing_tag: options.omit_last_closing_tag,
        validate: options.validate,
        wrap_conditionals: options.wrap_conditionals,
        effect_wrapper,
        dev: options.dev,
        delegate_events: options.delegate_events,
        delegated_events: &options.delegated_events,
        memo_wrapper,
        binding_names: options.source_names.bindings,
        location_base: location_base.as_deref(),
        component_names: options.source_names.components,
    };
    let universal = || {
        solid_compile::Generate::Universal(solid_compile::UniversalOptions {
            module_name,
            effect_wrapper,
            memo_wrapper,
            wrap_conditionals: options.wrap_conditionals,
        })
    };
    let generate = match options.generate {
        Generate::Dom => solid_compile::Generate::Dom(dom(module_name)),
        Generate::Ssr => solid_compile::Generate::Ssr(solid_compile::SsrOptions {
            module_name,
            hydratable: options.hydratable,
            validate: options.validate,
            wrap_conditionals: options.wrap_conditionals,
            memo_wrapper,
            component_names: options.source_names.components,
            location_base: location_base.as_deref(),
            hoist_props: options.hoist_props,
            dev: options.dev,
        }),
        Generate::Universal => universal(),
        // Dynamic mode without a renderer named "dom" is universal output (every other
        // renderer is ignored). The DOM half compiles as `Generate::Dom` does under the same
        // options.
        Generate::Dynamic => match options
            .renderers
            .iter()
            .find(|renderer| renderer.name == "dom")
        {
            None => universal(),
            Some(renderer) => solid_compile::Generate::Dynamic(solid_compile::DynamicOptions {
                dom: dom(renderer.module_name.as_deref().unwrap_or(module_name)),
                module_name,
                elements: &renderer.elements,
            }),
        },
    };
    run(&solid_compile::TransformOptions {
        filename,
        require_import_source: options.require_import_source.as_deref(),
        tsrx: is_tsrx(options.syntax, filename),
        source_map: options.source_map,
        static_marker: &options.static_marker,
        built_ins: &options.built_ins,
        lower_show: options.lower_show,
        generate,
        passes,
    })
}

/// Project authored TSRX into valid TSX for typechecking tools.
///
/// This unstable API shares the compiler's TSRX frontend with [`compile`], then emits and parses
/// an independently typecheckable TSX projection for TypeScript-based tooling.
#[cfg(all(feature = "tsrx", not(feature = "node")))]
pub fn project_tsrx_for_typecheck(
    source: &str,
    options: &solid_tsrx_typecheck::TsrxTypecheckProjectionOptions,
) -> Result<solid_tsrx_typecheck::TsrxTypecheckProjection, CompileError> {
    solid_tsrx_typecheck::project_tsrx_for_typecheck(source, options).map_err(|error| {
        match error.kind {
            solid_tsrx::FrontendErrorKind::Parse => CompileError::parse(error.message),
            solid_tsrx::FrontendErrorKind::Transform => CompileError::transform(error.message),
        }
    })
}
