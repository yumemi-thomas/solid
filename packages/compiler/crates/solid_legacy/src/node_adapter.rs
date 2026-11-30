//! What the Node `transform` runs on legacy. The napi host turns its options into
//! [`CompileOptions`]; a `generate` mode those cannot name takes
//! [`transform_unsupported_generate`].

use oxc_allocator::Allocator;
use oxc_parser::{ParseOptions, Parser};

use crate::{CompileError, CompileOptions, CompileOutput};

const UNSUPPORTED_GENERATE: &str =
    "The @solidjs/compiler backend implements DOM, SSR, universal, and dynamic modes only";

/// [`crate::compile`] as the Node `transform` runs it: an empty `module_name` is accepted.
pub fn transform(code: &str, options: &CompileOptions) -> Result<CompileOutput, CompileError> {
    crate::compiler::compile_for_node_adapter(code, options)
}

/// The Node `transform` for a `generate` mode legacy does not implement, in its established
/// error order: the module's parse error, then the module untouched when
/// `require_import_source` skips it, then the unsupported-mode error.
pub fn transform_unsupported_generate(
    code: &str,
    filename: Option<&str>,
    require_import_source: Option<&str>,
) -> Result<String, String> {
    let source_type = crate::config::source_type_for_filename(filename)?;
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, code, source_type)
        .with_options(ParseOptions {
            preserve_parens: false,
            ..ParseOptions::default()
        })
        .parse();
    if let Some(error) = crate::shared::parser::first_parser_error(parsed.diagnostics) {
        return Err(error);
    }
    if let Some(lib) = require_import_source
        && !crate::compiler::has_jsx_import_source(&parsed.program, code, lib)
    {
        return Ok(code.to_owned());
    }
    Err(UNSUPPORTED_GENERATE.into())
}
