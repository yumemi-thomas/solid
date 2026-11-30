//! The compiler behind the napi option and result types.

use crate::api::{self, CompileOptions, Generate, Renderer, SourceNames, Syntax, Wrapper};
use crate::options::{
    DirectiveImportOption, ServerFunctionMeta, TransformDirectivesOptions,
    TransformDirectivesResult, TransformLazyOptions, TransformOptions, TransformPassesOption,
    TransformRefreshOptions, TransformResult, TransformSourceNamesOptions,
};
use napi::{Either, Error, Result};

fn to_napi(output: solid_compile::Output) -> TransformResult {
    let (css, css_hash) = match output.css {
        Some(stylesheet) => (Some(stylesheet.css), stylesheet.hash),
        None => (None, None),
    };
    TransformResult {
        code: output.code,
        map: output.map,
        css,
        css_hash,
    }
}

fn error(diagnostic: solid_compile::Diagnostic) -> Error {
    Error::from_reason(diagnostic.message)
}

pub fn transform_lazy(
    code: &str,
    options: Option<&TransformLazyOptions>,
) -> Result<TransformResult> {
    let options = solid_compile::LazyOptions {
        filename: options.and_then(|o| o.filename.as_deref()),
        source_map: options.and_then(|o| o.source_map).unwrap_or(false),
    };
    solid_compile::transform_lazy(code, &options)
        .map(to_napi)
        .map_err(error)
}

pub fn transform_refresh(
    code: &str,
    options: Option<&TransformRefreshOptions>,
) -> Result<TransformResult> {
    let bundler = bundler(options.and_then(|o| o.bundler.as_deref()))?;
    if options.and_then(|o| o.jsx) == Some(true) {
        return Err(Error::from_reason(
            "transformRefresh does not support `jsx: true` (JSX-granularity mode); pass `jsx: false` like vite-plugin-solid does",
        ));
    }
    let options = solid_compile::RefreshOptions {
        filename: options.and_then(|o| o.filename.as_deref()),
        bundler,
        fix_render: options.and_then(|o| o.fix_render).unwrap_or(true),
        granular: options.and_then(|o| o.granular).unwrap_or(true),
        import_source: options.and_then(|o| o.import_source.as_deref()),
        source_map: options.and_then(|o| o.source_map).unwrap_or(false),
    };
    solid_compile::transform_refresh(code, &options)
        .map(to_napi)
        .map_err(error)
}

fn bundler(bundler: Option<&str>) -> Result<solid_compile::Bundler> {
    match bundler {
        None | Some("standard") => Ok(solid_compile::Bundler::Standard),
        Some("vite") => Ok(solid_compile::Bundler::Vite),
        Some(other) => Err(Error::from_reason(format!(
            "transformRefresh `bundler` option must be \"vite\" or \"standard\", got {other:?}"
        ))),
    }
}

/// `transform`'s `passes`, with `transformRefresh`'s defaults.
fn passes(option: Option<&TransformPassesOption>) -> Result<solid_compile::Passes<'_>> {
    let Some(option) = option else {
        return Ok(solid_compile::Passes::default());
    };
    let refresh = match &option.refresh {
        None => None,
        Some(refresh) => Some(solid_compile::RefreshPass {
            bundler: bundler(refresh.bundler.as_deref())?,
            fix_render: refresh.fix_render.unwrap_or(true),
            granular: refresh.granular.unwrap_or(true),
            import_source: refresh.import_source.as_deref(),
        }),
    };
    Ok(solid_compile::Passes {
        lazy: option.lazy.unwrap_or(false),
        refresh,
    })
}

pub fn transform_source_names(
    code: &str,
    options: Option<&TransformSourceNamesOptions>,
) -> Result<TransformResult> {
    let options = solid_compile::SourceNamesOptions {
        filename: options.and_then(|o| o.filename.as_deref()),
        locations: options.and_then(|o| o.locations).unwrap_or(true),
        root: options.and_then(|o| o.root.as_deref()),
        source_map: options.and_then(|o| o.source_map).unwrap_or(false),
    };
    solid_compile::transform_source_names(code, &options)
        .map(to_napi)
        .map_err(error)
}

pub fn transform_directives(
    code: &str,
    options: Option<&TransformDirectivesOptions>,
) -> Result<TransformDirectivesResult> {
    let client = match options.and_then(|o| o.mode.as_deref()) {
        Some("server") => false,
        Some("client") => true,
        _ => {
            return Err(Error::from_reason(
                "transformDirectives requires a `mode` option of \"server\" or \"client\"",
            ));
        }
    };
    let dev = match options.and_then(|o| o.env.as_deref()) {
        None | Some("production") => false,
        Some("development") => true,
        _ => {
            return Err(Error::from_reason(
                "transformDirectives `env` option must be \"production\" or \"development\"",
            ));
        }
    };
    let options = solid_compile::DirectivesOptions {
        filename: options.and_then(|o| o.filename.as_deref()),
        root: options.and_then(|o| o.root.as_deref()),
        client,
        dev,
        directive: options.and_then(|o| o.directive.as_deref()),
        source_map: options.and_then(|o| o.source_map).unwrap_or(false),
        register: options.and_then(|o| o.register.as_ref()).map(import_option),
        create: options.and_then(|o| o.create.as_ref()).map(import_option),
    };
    let output = solid_compile::transform_directives(code, &options).map_err(error)?;
    // Warnings go to stderr.
    for diagnostic in &output.diagnostics {
        eprintln!("{}", diagnostic.message);
    }
    Ok(TransformDirectivesResult {
        code: output.code,
        map: output.map,
        valid: output.server_functions.valid,
        functions: output
            .server_functions
            .functions
            .into_iter()
            .map(|function| ServerFunctionMeta {
                id: function.id,
                name: function.name,
                exports: function.exports,
            })
            .collect(),
    })
}

fn import_option(option: &DirectiveImportOption) -> solid_compile::ImportOption<'_> {
    solid_compile::ImportOption {
        default: option.kind.as_deref() == Some("default"),
        name: option.name.as_deref(),
        source: &option.source,
    }
}

/// The JSX transform: the napi options decoded into the Rust API's [`CompileOptions`] (the
/// public defaults applied), and a `generate` mode it does not implement reported after the
/// module's parse error.
pub fn transform(code: &str, options: Option<TransformOptions>) -> Result<TransformResult> {
    let options = options.unwrap_or_default();
    // Same fallthrough as the Babel plugin's `isTsrxSource`: any value other than "tsrx"/"jsx"
    // behaves as "auto".
    let syntax = match options.syntax.as_deref() {
        Some("tsrx") => Syntax::Tsrx,
        Some("jsx") => Syntax::Jsx,
        _ => Syntax::Auto,
    };
    let generate = match options.generate.as_deref() {
        None | Some("dom") => Generate::Dom,
        Some("ssr") => Generate::Ssr,
        Some("universal") => Generate::Universal,
        Some("dynamic") => Generate::Dynamic,
        Some(_) => {
            let filename = options.filename.as_deref();
            return solid_compile::transform_unknown_generate(
                code,
                filename,
                api::is_tsrx(syntax, filename),
                options.require_import_source.as_deref(),
            )
            .map(to_napi)
            .map_err(error);
        }
    };
    let passes_option = options.passes;
    let passes = passes(passes_option.as_ref())?;
    let dev = options.dev.unwrap_or(false);
    let options = CompileOptions {
        filename: options.filename,
        root: options.root,
        syntax,
        module_name: options
            .module_name
            .unwrap_or_else(|| api::DEFAULT_MODULE_NAME.to_owned()),
        generate,
        hydratable: options.hydratable.unwrap_or(false),
        hoist_props: options.hoist_props.unwrap_or(true),
        dev,
        // `sourceNames` follows `dev`: unset, every kind is `dev`; in the object form each kind
        // left unspecified is `dev`. Production output is untouched unless asked for. Same
        // resolution as the Babel plugin's `sourceNames()`.
        source_names: match options.source_names {
            None => SourceNames::all(dev),
            Some(Either::A(enabled)) => SourceNames::all(enabled),
            Some(Either::B(picked)) => SourceNames {
                components: picked.components.unwrap_or(dev),
                bindings: picked.bindings.unwrap_or(dev),
                locations: picked.locations.unwrap_or(dev),
            },
        },
        source_map: options.source_map.unwrap_or(false),
        context_to_custom_elements: options.context_to_custom_elements.unwrap_or(true),
        delegate_events: options.delegate_events.unwrap_or(true),
        delegated_events: options.delegated_events.unwrap_or_default(),
        omit_quotes: options.omit_quotes.unwrap_or(true),
        omit_attribute_spacing: options.omit_attribute_spacing.unwrap_or(true),
        inline_styles: options.inline_styles.unwrap_or(true),
        effect_wrapper: wrapper(options.effect_wrapper),
        wrap_conditionals: options.wrap_conditionals.unwrap_or(true),
        lower_show: options.lower_show.unwrap_or(!dev),
        memo_wrapper: wrapper(options.memo_wrapper),
        static_marker: options.static_marker.unwrap_or_else(|| "@static".into()),
        require_import_source: options.require_import_source,
        validate: options.validate.unwrap_or(true),
        omit_nested_closing_tags: options.omit_nested_closing_tags.unwrap_or(false),
        omit_last_closing_tag: options.omit_last_closing_tag.unwrap_or(true),
        built_ins: options
            .built_ins
            .unwrap_or_else(solid_compile::default_built_ins),
        renderers: options
            .renderers
            .unwrap_or_default()
            .into_iter()
            .map(|renderer| Renderer {
                name: renderer.name,
                module_name: renderer.module_name,
                elements: renderer.elements,
            })
            .collect(),
    };
    api::transform(code, &options, passes)
        .map(to_napi)
        .map_err(error)
}

fn wrapper(option: Option<Either<bool, String>>) -> Wrapper {
    match option {
        None | Some(Either::A(true)) => Wrapper::Default,
        Some(Either::A(false)) => Wrapper::Disabled,
        Some(Either::B(name)) => Wrapper::Name(name),
    }
}
