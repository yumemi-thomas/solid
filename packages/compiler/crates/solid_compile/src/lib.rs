//! The pipeline: parse once, compute the facts every pass needs on the untouched tree, run the
//! passes in order on that one tree, and print once.
//!
//! Each public function is one of the compiler's entry points, as a choice of passes.

use oxc_allocator::Allocator;
pub use solid_kernel::Diagnostic;
use solid_kernel::{Diagnostics, Document, SourceType};
use solid_passes::{Lazy, Pass, PassCx};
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
    let facts = solid_semantic::analyze(&module, needs, &Options::default());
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
            source_type: solid_syntax::lenient_source_type(filename),
            source_map: options.source_map,
            when_unchanged: WhenUnchanged::ReturnSource,
        },
    )
}
