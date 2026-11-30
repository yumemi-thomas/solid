//! solid-refresh HMR transform — the dev-only pass that registers components
//! with the solid-refresh runtime so edits hot-swap instead of reloading.
//! Ported from the `solid-refresh` Babel plugin (v0.8.0-next.7, the version
//! vite-plugin-solid ships) with `jsx: false` semantics — the option surface
//! vite-plugin-solid exercises (`{ bundler: 'vite', fixRender: true,
//! jsx: false }`).
//!
//! The runtime ABI is frozen: `$$registry()`, `$$component(registry, name,
//! component, { location?, signature?, dependencies? })`, `$$refresh(bundler,
//! hot, registry)`, and `$$decline(bundler, hot)`. The import source is
//! configurable (`importSource`) because the runtime also ships as the
//! dev-only `solid-js/refresh` entry; the default stays `"solid-refresh"` to
//! match the Babel plugin byte-for-byte.
//!
//! Signature hashes reuse the directive pass's `xxhash32` port and a
//! Babel-generator-faithful printer (`signature.rs`) so HMR keeps treating
//! unchanged components as unchanged when tooling swaps over.

mod signature;
mod transform;

use oxc_allocator::Allocator;
use oxc_codegen::{Codegen, CodegenOptions};
use oxc_parser::{ParseOptions, Parser};

use crate::config::{PassOutput, secondary_source_type};
use transform::{Bundler, RefreshConfig, RefreshTransform};

pub const DEFAULT_IMPORT_SOURCE: &str = "solid-refresh";

/// `transformRefresh`'s options, as the napi host received them (see its
/// `TransformRefreshOptions` for each field).
#[derive(Default)]
pub struct RefreshOptions {
    pub filename: Option<String>,
    pub bundler: Option<String>,
    pub fix_render: Option<bool>,
    pub granular: Option<bool>,
    pub jsx: Option<bool>,
    pub import_source: Option<String>,
    pub source_map: Option<bool>,
}

pub fn transform_refresh(code: String, options: RefreshOptions) -> Result<PassOutput, String> {
    let bundler = match options.bundler.as_deref() {
        None | Some("standard") => Bundler::Standard,
        Some("vite") => Bundler::Vite,
        Some(other) => {
            return Err(format!(
                "transformRefresh `bundler` option must be \"vite\" or \"standard\", got {other:?}"
            ));
        }
    };
    if options.jsx == Some(true) {
        return Err(
            "transformRefresh does not support `jsx: true` (JSX-granularity mode); pass `jsx: false` like vite-plugin-solid does"
                .into(),
        );
    }

    let config = RefreshConfig {
        bundler,
        fix_render: options.fix_render.unwrap_or(true),
        granular: options.granular.unwrap_or(true),
        filename: options.filename.clone(),
        import_source: options
            .import_source
            .clone()
            .unwrap_or_else(|| DEFAULT_IMPORT_SOURCE.to_string()),
    };

    let source_type = secondary_source_type(options.filename.as_deref());
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, &code, source_type)
        .with_options(ParseOptions {
            preserve_parens: false,
            ..ParseOptions::default()
        })
        .parse();
    if let Some(error) = crate::shared::parser::first_parser_error(parsed.diagnostics) {
        return Err(error);
    }

    let mut program = parsed.program;
    let mut pass = RefreshTransform::new(&allocator, config, &code);
    let changed = pass.run(&mut program);
    drop(pass);

    if !changed {
        // Skipped modules (`@refresh skip`) and modules with nothing to
        // register come back untouched.
        return Ok(PassOutput { code, map: None });
    }

    let build = Codegen::new()
        .with_options(CodegenOptions {
            source_map_path: options.source_map.unwrap_or(false).then(|| {
                std::path::PathBuf::from(options.filename.as_deref().unwrap_or("module.tsx"))
            }),
            ..CodegenOptions::default()
        })
        .build(&program);

    Ok(PassOutput {
        code: build.code,
        map: build.map.map(|map| map.to_json_string()),
    })
}
