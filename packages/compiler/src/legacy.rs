//! The legacy compiler behind the napi option and result types: each export's options become
//! legacy's plain ones here, and its results and error messages come back as napi's.

use napi::{Either, Error, Result};
use solid_legacy::{CompileOptions, Generate, Renderer, SourceNames, Syntax, Wrapper};

use crate::options::{
    DirectiveImportOption, ServerFunctionMeta, TransformDirectivesOptions,
    TransformDirectivesResult, TransformLazyOptions, TransformOptions, TransformRefreshOptions,
    TransformResult, TransformSourceNamesOptions,
};

fn pass_result(
    output: std::result::Result<solid_legacy::PassOutput, String>,
) -> Result<TransformResult> {
    let output = output.map_err(Error::from_reason)?;
    Ok(TransformResult {
        code: output.code,
        map: output.map,
        css: None,
        css_hash: None,
    })
}

pub fn transform_directives(
    code: String,
    options: Option<TransformDirectivesOptions>,
) -> Result<TransformDirectivesResult> {
    let import = |option: DirectiveImportOption| solid_legacy::DirectiveImport {
        kind: option.kind,
        name: option.name,
        source: option.source,
    };
    let options = options.map_or_else(Default::default, |options| {
        solid_legacy::DirectivesOptions {
            filename: options.filename,
            root: options.root,
            mode: options.mode,
            env: options.env,
            directive: options.directive,
            source_map: options.source_map,
            register: options.register.map(import),
            create: options.create.map(import),
        }
    });
    let output = solid_legacy::transform_directives(code, options).map_err(Error::from_reason)?;
    Ok(TransformDirectivesResult {
        code: output.code,
        map: output.map,
        valid: output.valid,
        functions: output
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

pub fn transform_lazy(
    code: String,
    options: Option<TransformLazyOptions>,
) -> Result<TransformResult> {
    let options = options.map_or_else(Default::default, |options| solid_legacy::LazyOptions {
        filename: options.filename,
        source_map: options.source_map,
    });
    pass_result(solid_legacy::transform_lazy(code, options))
}

pub fn transform_refresh(
    code: String,
    options: Option<TransformRefreshOptions>,
) -> Result<TransformResult> {
    let options = options.map_or_else(Default::default, |options| solid_legacy::RefreshOptions {
        filename: options.filename,
        bundler: options.bundler,
        fix_render: options.fix_render,
        granular: options.granular,
        jsx: options.jsx,
        import_source: options.import_source,
        source_map: options.source_map,
    });
    pass_result(solid_legacy::transform_refresh(code, options))
}

pub fn transform_source_names(
    code: String,
    options: Option<TransformSourceNamesOptions>,
) -> Result<TransformResult> {
    let options = options.map_or_else(Default::default, |options| {
        solid_legacy::SourceNamesPassOptions {
            filename: options.filename,
            locations: options.locations,
            root: options.root,
            source_map: options.source_map,
        }
    });
    pass_result(solid_legacy::transform_source_names(code, options))
}

/// The JSX transform on legacy.
pub fn transform(code: String, options: Option<TransformOptions>) -> Result<TransformResult> {
    let options = options.unwrap_or_default();
    let Some(generate) = generate(options.generate.as_deref()) else {
        let code = solid_legacy::transform_unsupported_generate(
            &code,
            options.filename.as_deref(),
            options.require_import_source.as_deref(),
        )
        .map_err(Error::from_reason)?;
        return Ok(TransformResult {
            code,
            map: None,
            css: None,
            css_hash: None,
        });
    };
    let output = solid_legacy::transform(&code, &compile_options(options, generate))
        .map_err(|error| Error::from_reason(error.to_string()))?;
    Ok(TransformResult {
        code: output.code,
        map: output.source_map,
        css: output.css,
        css_hash: output.css_hash,
    })
}

/// The `generate` modes legacy implements.
fn generate(generate: Option<&str>) -> Option<Generate> {
    match generate.unwrap_or("dom") {
        "dom" => Some(Generate::Dom),
        "ssr" => Some(Generate::Ssr),
        "universal" => Some(Generate::Universal),
        "dynamic" => Some(Generate::Dynamic),
        _ => None,
    }
}

fn compile_options(options: TransformOptions, generate: Generate) -> CompileOptions {
    // Same fallthrough as the Babel plugin's `isTsrxSource`: any value other
    // than "tsrx"/"jsx" behaves as "auto".
    let syntax = match options.syntax.as_deref() {
        Some("tsrx") => Syntax::Tsrx,
        Some("jsx") => Syntax::Jsx,
        _ => Syntax::Auto,
    };
    let dev = options.dev.unwrap_or(false);
    CompileOptions {
        filename: options.filename,
        root: options.root,
        syntax,
        module_name: options
            .module_name
            .unwrap_or_else(|| solid_legacy::DEFAULT_MODULE_NAME.to_string()),
        generate,
        hydratable: options.hydratable.unwrap_or(false),
        hoist_props: options.hoist_props.unwrap_or(true),
        dev,
        // `sourceNames` follows `dev`: unset, every kind is `dev`; in the
        // object form each kind left unspecified is `dev`. Production output
        // is untouched unless asked for. Same resolution as the Babel
        // plugin's `sourceNames()`.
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
            .unwrap_or_else(solid_legacy::default_built_ins),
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
    }
}

fn wrapper(option: Option<Either<bool, String>>) -> Wrapper {
    match option {
        None | Some(Either::A(true)) => Wrapper::Default,
        Some(Either::A(false)) => Wrapper::Disabled,
        Some(Either::B(name)) if name.is_empty() => Wrapper::Disabled,
        Some(Either::B(name)) => Wrapper::Name(name),
    }
}
