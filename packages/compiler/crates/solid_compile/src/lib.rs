//! The pipeline: parse once, compute the facts every pass needs on the untouched tree, run the
//! passes in order on that one tree, and print once.
//!
//! Each public function is one of the compiler's entry points, as a choice of passes.

use oxc_allocator::Allocator;
pub use solid_kernel::Diagnostic;
use solid_kernel::{Diagnostics, Document, SourceType};
pub use solid_passes::Bundler;
use solid_passes::{Lazy, Pass, PassCx, Refresh, SourceNames};
use solid_semantic::{Needs, Options};

pub struct Output {
    pub code: String,
    pub map: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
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
        });
    }
    let printed = solid_kernel::print(&module.program, run.source_map.then_some(path));
    Ok(Output {
        code: printed.code,
        map: printed.map,
        diagnostics: diagnostics.into_vec(),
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
        return Ok(Output {
            code: source.to_owned(),
            map: None,
            diagnostics: Vec::new(),
        });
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

/// The solid-refresh HMR pass on its own (`transformRefresh`).
pub fn transform_refresh(source: &str, options: &RefreshOptions<'_>) -> Result<Output, Diagnostic> {
    let refresh = Refresh {
        bundler: options.bundler,
        fix_render: options.fix_render,
        granular: options.granular,
        location_base: options
            .filename
            .map(|filename| solid_kernel::location::relative_path(None, filename)),
        import_source: options.import_source.unwrap_or("solid-refresh").to_owned(),
    };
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
        return Ok(Output {
            code: source.to_owned(),
            map: None,
            diagnostics: Vec::new(),
        });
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
