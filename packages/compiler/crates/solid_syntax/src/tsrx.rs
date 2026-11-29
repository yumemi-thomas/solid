//! TSRX sources, through the frontend legacy shares (`solid_tsrx`).
//!
//! The engine validates the module and its tape becomes the semantic IR; the parser's legal-TSX
//! scaffold, parsed once with oxc, becomes the module's tree, with each control-flow construct
//! lowered to the Solid JSX legacy builds (`Show`, `For`, `Switch`/`Match`, `Errored`/`Loading`,
//! code-block IIFEs). Authored nodes keep their authored spans; generated ones get the spans
//! legacy gives them with source maps on, empty ones cleared to `(0, 0)`.
//!
//! As built (slice S3): template sites (dynamic tags, shorthand attributes, raw scripts) and
//! `<style>` are not lowered yet, and the caller compiles TSRX only with source maps.

use oxc_allocator::Allocator;
use oxc_ast::ast::{BindingIdentifier, JSXElementName, JSXOpeningElement};
use oxc_ast_visit::{Visit, walk};
use oxc_span::{SourceType, Span};
use rustc_hash::FxHashSet;
use solid_kernel::Diagnostic;
use solid_tsrx::{
    FrontendError, leaf::LeafProgram, lower, semantic::TemplateSite, spans::clear_generated_spans,
};

use crate::Module;

/// What the frontend makes of a TSRX module it accepts.
pub enum Lowered<'a> {
    Module(Module<'a>),
    /// The module holds something the lowering does not build yet.
    Unsupported(&'static str),
}

fn error(error: FrontendError) -> Diagnostic {
    let code = match error.kind {
        solid_tsrx::FrontendErrorKind::Parse => "solid/parse",
        solid_tsrx::FrontendErrorKind::Transform => "solid/transform",
    };
    Diagnostic::error(code, Span::default(), error.message)
}

/// Runs the TSRX engine and lowers its tape to the semantic IR, as legacy's frontend does
/// before anything else: the error legacy reports, if either rejects the module.
pub fn check(source: &str, filename: Option<&str>) -> Result<(), Diagnostic> {
    let tape = solid_tsrx::parse_tape(source, filename.unwrap_or("input.tsrx")).map_err(error)?;
    solid_tsrx::lower_semantic(source, &tape).map_err(error)?;
    Ok(())
}

/// Lowers a TSRX module to the tree legacy compiles with source maps on: the engine runs once,
/// the scaffold is parsed once.
pub fn lower<'a>(
    allocator: &'a Allocator,
    source: &'a str,
    filename: Option<&str>,
) -> Result<Lowered<'a>, Diagnostic> {
    let tape = solid_tsrx::parse_tape(source, filename.unwrap_or("input.tsrx")).map_err(error)?;
    let semantic = solid_tsrx::lower_semantic(source, &tape).map_err(error)?;
    // Legacy plans the scoped styles here; with no `<style>` the plan is empty and cannot fail.
    if let Some(site) = semantic.template_sites.first() {
        return Ok(Lowered::Unsupported(match site {
            TemplateSite::DynamicElement { .. } => "TSRX dynamic tag",
            TemplateSite::ShorthandAttribute { .. } => "TSRX shorthand attribute",
            TemplateSite::RawTextScript(_) => "TSRX raw script",
            TemplateSite::StyleElement { .. } => "TSRX <style>",
        }));
    }
    lower::check_supported(&semantic).map_err(error)?;
    let mut leaves = LeafProgram::parse(allocator, source).map_err(error)?;
    lower::check_control_count(&leaves, &semantic).map_err(error)?;
    let lower::Replaced {
        mut code_blocks,
        parenthesized_starts,
        ..
    } = lower::replace_controls(allocator, &mut leaves, &semantic).map_err(error)?;
    lower::finalize_code_blocks(
        allocator,
        &mut leaves.program,
        &mut code_blocks,
        &parenthesized_starts,
    )
    .map_err(error)?;
    lower::sanitize_text(&mut leaves.program, source);
    let mut program = leaves.finish(source);
    clear_generated_spans(&mut program, true);
    Ok(Lowered::Module(Module {
        program,
        source_type: SourceType::tsx(),
        source,
        tsrx: true,
    }))
}

/// Whether legacy would take a built-in tag at offset 0 for a shadowed one: it keys shadowing
/// by span start, and every generated tag with an empty span sits at 0, so one shadowed tag
/// there shadows them all. Answered conservatively: some built-in tag sits at 0 and the module
/// declares a binding of that name anywhere.
pub fn shares_shadowed_start(module: &Module<'_>, built_ins: &[&str]) -> bool {
    let mut scan = Scan {
        built_ins,
        tags: FxHashSet::default(),
        bindings: FxHashSet::default(),
    };
    scan.visit_program(&module.program);
    scan.tags.iter().any(|tag| scan.bindings.contains(tag))
}

struct Scan<'s> {
    built_ins: &'s [&'s str],
    tags: FxHashSet<String>,
    bindings: FxHashSet<String>,
}

impl<'a> Visit<'a> for Scan<'_> {
    fn visit_jsx_opening_element(&mut self, element: &JSXOpeningElement<'a>) {
        let name = match &element.name {
            JSXElementName::Identifier(identifier) => {
                Some((identifier.name.as_str(), identifier.span))
            }
            JSXElementName::IdentifierReference(identifier) => {
                Some((identifier.name.as_str(), identifier.span))
            }
            _ => None,
        };
        if let Some((name, span)) = name
            && span.start == 0
            && self.built_ins.contains(&name)
        {
            self.tags.insert(name.to_owned());
        }
        walk::walk_jsx_opening_element(self, element);
    }

    fn visit_binding_identifier(&mut self, identifier: &BindingIdentifier<'a>) {
        if self.built_ins.contains(&identifier.name.as_str()) {
            self.bindings.insert(identifier.name.as_str().to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use oxc_ast::ast::{IdentifierReference, JSXElement};

    use super::*;

    fn lowered<'a>(allocator: &'a Allocator, source: &'a str) -> Lowered<'a> {
        lower(allocator, source, Some("view.tsrx")).expect("valid TSRX")
    }

    #[test]
    fn generated_nodes_are_unspanned_and_authored_leaves_keep_their_spans() {
        let source = "export const View = ({ ready }) => @if (ready) { <p>yes</p> };";
        let allocator = Allocator::default();
        let Lowered::Module(module) = lowered(&allocator, source) else {
            panic!("refused");
        };
        assert!(module.is_tsrx());
        assert_eq!(module.program.source_text, source);
        struct Find(Vec<(String, Span)>);
        impl<'a> Visit<'a> for Find {
            fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
                let name = element.opening_element.name.to_string();
                self.0.push((name, element.span));
                walk::walk_jsx_element(self, element);
            }
            fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
                self.0.push((identifier.name.to_string(), identifier.span));
            }
        }
        let mut find = Find(Vec::new());
        find.visit_program(&module.program);
        let at = |text: &str, skip: usize| {
            let start = (source.find(text).unwrap() + skip) as u32;
            Span::new(start, start + (text.len() - skip) as u32)
        };
        assert!(find.0.contains(&("Show".into(), Span::default())));
        assert!(find.0.contains(&("ready".into(), at("@if (ready", 5))));
        assert!(find.0.contains(&("p".into(), at("<p>yes</p>", 0))));
        assert!(!shares_shadowed_start(&module, &["Show"]));
    }

    #[test]
    fn template_sites_are_refused() {
        for (source, reason) in [
            ("export const V = (as) => <{as} />;", "TSRX dynamic tag"),
            (
                "export function V({ value }) @{ <input {value} /> }",
                "TSRX shorthand attribute",
            ),
            (
                "export function V() @{ <div><style>.a { color: red; }</style></div> }",
                "TSRX <style>",
            ),
        ] {
            let allocator = Allocator::default();
            match lowered(&allocator, source) {
                Lowered::Unsupported(refused) => assert_eq!(refused, reason, "{source}"),
                Lowered::Module(_) => panic!("lowered {source}"),
            }
        }
    }

    #[test]
    fn a_binding_named_like_a_generated_tag_is_refused() {
        let source =
            "import { Show } from './mine';\nexport const V = ({ a }) => @if (a) { <p>a</p> };";
        let allocator = Allocator::default();
        let Lowered::Module(module) = lowered(&allocator, source) else {
            panic!("refused");
        };
        assert!(shares_shadowed_start(&module, &["Show", "For"]));
        assert!(!shares_shadowed_start(&module, &["For"]));
    }
}
