//! The rebuilt pipeline behind the napi option and result types.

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
    // Warnings go to stderr, as the legacy pass printed them.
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

/// The JSX transform on the rebuild, for the modules it implements: `None` when the module (or
/// an option) is outside what is ported, and the caller must compile it with legacy.
/// `generate: "dom"`, `"ssr"`, `"universal"` and `"dynamic"` are ported.
pub fn try_transform(
    code: &str,
    options: Option<&TransformOptions>,
) -> Option<Result<TransformResult>> {
    transform_or_reason(code, options).ok()
}

/// [`try_transform`], with the reason the rebuild refused the module (the first unported
/// construct or option) in place of `None`.
pub fn transform_or_reason(
    code: &str,
    options: Option<&TransformOptions>,
) -> std::result::Result<Result<TransformResult>, &'static str> {
    let default = TransformOptions::default();
    let options = options.unwrap_or(&default);
    // Dynamic mode without a renderer named "dom" is universal output (legacy ignores every
    // other renderer).
    let dom_renderer = options
        .renderers
        .iter()
        .flatten()
        .find(|renderer| renderer.name == "dom");
    let (ssr, universal, dynamic) = match options.generate.as_deref() {
        None | Some("dom") => (false, false, None),
        Some("ssr") => (true, false, None),
        Some("universal") => (false, true, None),
        Some("dynamic") => match dom_renderer {
            None => (false, true, None),
            Some(renderer) => (false, false, Some(renderer)),
        },
        Some(_) => {
            let filename = options.filename.as_deref();
            let tsrx = match options.syntax.as_deref() {
                Some("tsrx") => true,
                Some("jsx") => false,
                _ => filename.is_some_and(|name| name.ends_with(".tsrx")),
            };
            return Ok(solid_compile::transform_unknown_generate(
                code,
                filename,
                tsrx,
                options.require_import_source.as_deref(),
            )
            .map(to_napi)
            .map_err(error));
        }
    };
    let filename = options.filename.as_deref();
    let tsrx = match options.syntax.as_deref() {
        Some("tsrx") => true,
        Some("jsx") => false,
        _ => filename.is_some_and(|name| name.ends_with(".tsrx")),
    };
    let dev = options.dev.unwrap_or(false);
    let (components, bindings, locations) = match &options.source_names {
        None => (dev, dev, dev),
        Some(Either::A(enabled)) => (*enabled, *enabled, *enabled),
        Some(Either::B(picked)) => (
            picked.components.unwrap_or(dev),
            picked.bindings.unwrap_or(dev),
            picked.locations.unwrap_or(dev),
        ),
    };
    let default_built_ins;
    let built_ins = match &options.built_ins {
        Some(built_ins) => built_ins.as_slice(),
        None => {
            default_built_ins = solid_compile::default_built_ins();
            default_built_ins.as_slice()
        }
    };
    let location_base = filename
        .filter(|_| locations)
        .map(|filename| solid_compile::location::relative_path(options.root.as_deref(), filename));
    let memo_wrapper = match &options.memo_wrapper {
        None | Some(Either::A(true)) => Some("memo"),
        Some(Either::A(false)) => None,
        Some(Either::B(name)) if name.is_empty() => None,
        Some(Either::B(name)) => Some(name.as_str()),
    };
    let effect_wrapper = match &options.effect_wrapper {
        None | Some(Either::A(true)) => Some("effect"),
        Some(Either::A(false)) => None,
        Some(Either::B(name)) if name.is_empty() => None,
        Some(Either::B(name)) => Some(name.as_str()),
    };
    let module_name = options.module_name.as_deref().unwrap_or("@solidjs/web");
    let wrap_conditionals = options.wrap_conditionals.unwrap_or(true);
    let validate = options.validate.unwrap_or(true);
    let generate = if let Some(renderer) = dynamic {
        // The DOM half compiles as `generate: "dom"` does under the same options.
        let delegated_events = options.delegated_events.as_deref().unwrap_or_default();
        solid_compile::Generate::Dynamic(solid_compile::DynamicOptions {
            dom: solid_compile::DomOptions {
                module_name: renderer.module_name.as_deref().unwrap_or(module_name),
                hydratable: options.hydratable.unwrap_or(false),
                context_to_custom_elements: options.context_to_custom_elements.unwrap_or(true),
                omit_quotes: options.omit_quotes.unwrap_or(true),
                omit_attribute_spacing: options.omit_attribute_spacing.unwrap_or(true),
                inline_styles: options.inline_styles.unwrap_or(true),
                omit_nested_closing_tags: options.omit_nested_closing_tags.unwrap_or(false),
                omit_last_closing_tag: options.omit_last_closing_tag.unwrap_or(true),
                validate,
                wrap_conditionals,
                effect_wrapper,
                dev,
                delegate_events: options.delegate_events.unwrap_or(true),
                delegated_events,
                memo_wrapper,
                binding_names: bindings,
                location_base: location_base.as_deref(),
                component_names: components,
            },
            module_name,
            elements: &renderer.elements,
        })
    } else if universal {
        solid_compile::Generate::Universal(solid_compile::UniversalOptions {
            module_name,
            effect_wrapper,
            memo_wrapper,
            wrap_conditionals,
        })
    } else if ssr {
        solid_compile::Generate::Ssr(solid_compile::SsrOptions {
            module_name,
            hydratable: options.hydratable.unwrap_or(false),
            validate,
            wrap_conditionals,
            memo_wrapper,
            component_names: components,
            location_base: location_base.as_deref(),
            hoist_props: options.hoist_props.unwrap_or(true),
            dev,
        })
    } else {
        let delegated_events = options.delegated_events.as_deref().unwrap_or_default();
        solid_compile::Generate::Dom(solid_compile::DomOptions {
            module_name,
            hydratable: options.hydratable.unwrap_or(false),
            context_to_custom_elements: options.context_to_custom_elements.unwrap_or(true),
            omit_quotes: options.omit_quotes.unwrap_or(true),
            omit_attribute_spacing: options.omit_attribute_spacing.unwrap_or(true),
            inline_styles: options.inline_styles.unwrap_or(true),
            omit_nested_closing_tags: options.omit_nested_closing_tags.unwrap_or(false),
            omit_last_closing_tag: options.omit_last_closing_tag.unwrap_or(true),
            validate,
            wrap_conditionals,
            effect_wrapper,
            dev,
            delegate_events: options.delegate_events.unwrap_or(true),
            delegated_events,
            memo_wrapper,
            binding_names: bindings,
            location_base: location_base.as_deref(),
            component_names: components,
        })
    };
    let passes = match passes(options.passes.as_ref()) {
        Ok(passes) => passes,
        Err(error) => return Ok(Err(error)),
    };
    let transform_options = solid_compile::TransformOptions {
        filename,
        require_import_source: options.require_import_source.as_deref(),
        tsrx,
        source_map: options.source_map.unwrap_or(false),
        static_marker: options.static_marker.as_deref().unwrap_or("@static"),
        built_ins,
        lower_show: options.lower_show.unwrap_or(!dev),
        generate,
        passes,
    };
    match solid_compile::transform(code, &transform_options) {
        Ok(solid_compile::Transformed::Output(output)) => Ok(Ok(to_napi(output))),
        Ok(solid_compile::Transformed::Unsupported(unsupported)) => Err(unsupported.reason),
        Err(diagnostic) => Ok(Err(error(diagnostic))),
    }
}
