//! The canonical form of an outcome: what is left once the compiler's numbering is taken out.
//!
//! Two outcomes that differ only in how generated names are numbered (`_el$3` or `_el$7`), in
//! which order the hoisted declarations come (templates, `Symbol()` marks, helper imports), in
//! the order of a bare `var` list of generated names (SSR `Scope.push` temps) or of the
//! delegated-event array, have the same canonical form. Everything else, the body's statements
//! and expressions above all, is kept byte for byte, so a change in evaluation order or in a
//! template's text still shows (`docs/batch-5-numbering-design.md` §5.1).
//!
//! 1. The code is tokenized by oxc's parser, so string and template contents are never touched.
//!    An identifier matching `^_[A-Za-z]+\$\d*$` (`_el$`, `_tmpl$2`, `_v$`, `_c$`, `_ref$`,
//!    `_self$`, `_m$`, `_d$`…) is generated. Helper aliases (`_$name`) do not match.
//! 2. The prelude: top-level helper imports (every local is `_$name`), top-level `var`s of
//!    generated names with constant initializers (templates, `Symbol()` marks), every `var` of
//!    generated names without initializers, and the `…delegateEvents([…])` call. Generated names
//!    are renamed by first occurrence in the code outside the prelude, then in the prelude, to
//!    `_<base>$g1`, `_<base>$g2`…, one counter per base, so two bases never alias.
//! 3. The helper imports and constant declarations are sorted (by text, by canonical name) into
//!    one block at the first one's place; each bare `var` list and the delegated events are
//!    sorted in place.
//! 4. The source map (a Vite chain's last map, the transform's) becomes the sorted multiset of
//!    its mappings, each as (source, original line, original column, name, the canonical token
//!    at its generated position), after the sources and their contents. Column shifts from
//!    `_el$9` → `_el$10` and moved template lines do not show; a mapping to another source
//!    position does.
//! 5. The error, CSS and metadata are kept as they are. The error names the first error only, so
//!    a different first error (D5) shows.
//!
//! Code that does not parse is kept as it is.

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    ArrayExpressionElement, BindingPattern, Expression, ImportDeclarationSpecifier, Program,
    Statement, VariableDeclaration, VariableDeclarationKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::{Kind, Parser, config::TokensParserConfig};
use oxc_span::{GetSpan, SourceType, Span};
use rustc_hash::FxHashMap;

use crate::{Compiler, Input, Outcome, Task};

/// The canonical form of `outcome`, compiled from a file named `filename` (which decides how
/// the code parses: TypeScript, JSX).
pub fn canonical(outcome: &Outcome, filename: &str) -> Outcome {
    let Some(code) = Canonical::of(&outcome.code, filename) else {
        return outcome.clone();
    };
    Outcome {
        map: outcome
            .map
            .as_deref()
            .map(|map| match map.rsplit_once('\n') {
                // A Vite chain's maps, one per pass, joined by line breaks: only the last, the
                // transform's, maps into the code.
                Some((passes, last)) => {
                    let last = code.map(last).unwrap_or_else(|| last.to_owned());
                    format!("{passes}\n{last}")
                }
                None => code.map(map).unwrap_or_else(|| map.to_owned()),
            }),
        code: code.text,
        ..outcome.clone()
    }
}

/// Whether two outcomes of the same input have the same canonical form.
pub fn canonical_equal(a: &Outcome, b: &Outcome, filename: &str) -> bool {
    a == b || canonical(a, filename) == canonical(b, filename)
}

/// A generated name's base: `el` for `_el$` and `_el$12`.
fn generated_base(name: &str) -> Option<&str> {
    let rest = name.strip_prefix('_')?;
    let dollar = rest.find('$')?;
    let (base, digits) = (&rest[..dollar], &rest[dollar + 1..]);
    (!base.is_empty()
        && base.bytes().all(|b| b.is_ascii_alphabetic())
        && digits.bytes().all(|b| b.is_ascii_digit()))
    .then_some(base)
}

/// Text order with digit runs compared as numbers, so `_el$g2` sorts before `_el$g10`.
fn natural_order(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
                let (n, m) = (run(a), run(b));
                let (x, y) = (&a[..n], &b[..m]);
                fn trim(s: &[u8]) -> &[u8] {
                    &s[s.iter().take_while(|c| **c == b'0').count()..]
                }
                let (tx, ty) = (trim(x), trim(y));
                let order = tx.len().cmp(&ty.len()).then(tx.cmp(ty)).then(n.cmp(&m));
                if order.is_ne() {
                    return order;
                }
                (a, b) = (&a[n..], &b[m..]);
            }
            (Some(x), Some(y)) if x == y => (a, b) = (&a[1..], &b[1..]),
            (x, y) => return x.cmp(&y),
        }
    }
}

struct Canonical<'s> {
    source: &'s str,
    /// Each token's span, and its canonical text when it is a generated name.
    tokens: Vec<(Span, Option<String>)>,
    text: String,
}

/// A part of the code replaced in the canonical text.
struct Edit {
    span: Span,
    text: String,
}

#[derive(Default)]
struct Prelude {
    /// Top-level helper imports, whole statements.
    imports: Vec<Span>,
    /// Top-level `var` statements of constant generated declarations, and their declarators.
    constants: Vec<(Span, Vec<Span>)>,
    /// `var` lists of generated names without initializers: the declarators.
    bare: Vec<Vec<Span>>,
    /// The delegated-event arrays' elements, and the arrays.
    delegated: Vec<(Span, Vec<Span>)>,
}

impl Prelude {
    fn spans(&self) -> Vec<Span> {
        let mut spans: Vec<Span> = self.imports.clone();
        spans.extend(self.constants.iter().map(|(span, _)| *span));
        spans.extend(self.bare.iter().map(|list| covering(list)));
        spans.extend(self.delegated.iter().map(|(span, _)| *span));
        spans.sort_by_key(|span| span.start);
        spans
    }
}

fn covering(spans: &[Span]) -> Span {
    Span::new(spans[0].start, spans[spans.len() - 1].end)
}

impl<'s> Canonical<'s> {
    fn of(source: &'s str, filename: &str) -> Option<Self> {
        let first = SourceType::from_path(filename).unwrap_or_else(|_| SourceType::tsx());
        // The first reading without a diagnostic, else the first that recovered.
        let mut recovered = None;
        for source_type in [first, SourceType::ts(), SourceType::mjs()] {
            let allocator = Allocator::default();
            let parsed = Parser::new(&allocator, source, source_type)
                .with_config(TokensParserConfig)
                .parse();
            if parsed.fatal_error {
                continue;
            }
            let tokens = parsed
                .tokens
                .iter()
                .map(|token| (token.span(), token.kind()))
                .collect::<Vec<_>>();
            let canonical = Self::build(source, &parsed.program, &tokens);
            if parsed.diagnostics.is_empty() {
                return Some(canonical);
            }
            recovered.get_or_insert(canonical);
        }
        recovered
    }

    fn build(source: &'s str, program: &Program, tokens: &[(Span, Kind)]) -> Self {
        let prelude = prelude(program);
        let mut canonical = Canonical {
            source,
            tokens: tokens.iter().map(|(span, _)| (*span, None)).collect(),
            text: String::new(),
        };
        canonical.rename(tokens, &prelude.spans());
        canonical.text = canonical.assemble(&prelude);
        canonical
    }

    /// Names every generated identifier by first occurrence outside the prelude, then inside.
    fn rename(&mut self, tokens: &[(Span, Kind)], prelude: &[Span]) {
        let inside = |span: Span| {
            let at = prelude.partition_point(|p| p.end <= span.start);
            prelude
                .get(at)
                .is_some_and(|p| p.start <= span.start && span.end <= p.end)
        };
        let mut names: FxHashMap<&str, String> = FxHashMap::default();
        let mut counters: FxHashMap<&str, usize> = FxHashMap::default();
        for pass_inside in [false, true] {
            for (index, (span, kind)) in tokens.iter().enumerate() {
                if *kind != Kind::Ident || inside(*span) != pass_inside {
                    continue;
                }
                let name = &self.source[span.start as usize..span.end as usize];
                let Some(base) = generated_base(name) else {
                    continue;
                };
                let canonical = names.entry(name).or_insert_with(|| {
                    let counter = counters.entry(base).or_default();
                    *counter += 1;
                    format!("_{base}$g{counter}")
                });
                self.tokens[index].1 = Some(canonical.clone());
            }
        }
    }

    /// `span`'s code with generated names in canonical form.
    fn render(&self, span: Span) -> String {
        let mut out = String::new();
        let mut at = span.start as usize;
        let first = self.tokens.partition_point(|(t, _)| t.start < span.start);
        for (token, name) in &self.tokens[first..] {
            if token.end > span.end {
                break;
            }
            if let Some(name) = name {
                out.push_str(&self.source[at..token.start as usize]);
                out.push_str(name);
                at = token.end as usize;
            }
        }
        out.push_str(&self.source[at..span.end as usize]);
        out
    }

    /// The whole code, renamed, with the prelude sorted.
    fn assemble(&self, prelude: &Prelude) -> String {
        let mut edits = Vec::new();
        // Removed statements take the whitespace after them, so one `var` with two declarators
        // and two `var`s read the same.
        let removed = |span: Span| {
            let rest = &self.source[span.end as usize..];
            let blank = rest.len() - rest.trim_start().len();
            Span::new(span.start, span.end + blank as u32)
        };
        let mut block = |spans: Vec<Span>, mut entries: Vec<String>| {
            entries.sort_by(|a, b| natural_order(a, b));
            for (i, span) in spans.into_iter().enumerate() {
                edits.push(if i == 0 {
                    Edit {
                        span,
                        text: entries.join("\n"),
                    }
                } else {
                    Edit {
                        span: removed(span),
                        text: String::new(),
                    }
                });
            }
        };
        block(
            prelude.imports.clone(),
            prelude.imports.iter().map(|s| self.render(*s)).collect(),
        );
        block(
            prelude.constants.iter().map(|(span, _)| *span).collect(),
            prelude
                .constants
                .iter()
                .flat_map(|(_, declarators)| declarators)
                .map(|d| format!("var {};", self.render(*d)))
                .collect(),
        );
        let sorted_list = |spans: &[Span], separator: &str, edits: &mut Vec<Edit>| {
            let mut entries: Vec<String> = spans.iter().map(|s| self.render(*s)).collect();
            entries.sort_by(|a, b| natural_order(a, b));
            edits.push(Edit {
                span: covering(spans),
                text: entries.join(separator),
            });
        };
        for list in &prelude.bare {
            sorted_list(list, ", ", &mut edits);
        }
        for (_, elements) in &prelude.delegated {
            if !elements.is_empty() {
                sorted_list(elements, ", ", &mut edits);
            }
        }
        edits.sort_by_key(|edit| edit.span.start);
        let mut out = String::new();
        let mut at = 0u32;
        for edit in edits {
            out.push_str(&self.render(Span::new(at, edit.span.start)));
            out.push_str(&edit.text);
            at = edit.span.end;
        }
        out.push_str(&self.render(Span::new(at, self.source.len() as u32)));
        out
    }

    /// The map as a sorted multiset of mappings, keyed by the canonical token they start at.
    fn map(&self, map: &str) -> Option<String> {
        let map = oxc_sourcemap::SourceMap::from_json_string(map).ok()?;
        // (line, UTF-16 column) of each token start → the token's canonical text.
        let mut at: FxHashMap<(u32, u32), usize> = FxHashMap::default();
        let (mut line, mut column, mut offset) = (0u32, 0u32, 0usize);
        for (index, (span, _)) in self.tokens.iter().enumerate() {
            for ch in self.source[offset..span.start as usize].chars() {
                if ch == '\n' {
                    line += 1;
                    column = 0;
                } else {
                    column += ch.len_utf16() as u32;
                }
            }
            offset = span.start as usize;
            at.insert((line, column), index);
        }
        let mut out = String::new();
        for (source, content) in map.get_sources().zip(map.get_source_contents()) {
            out.push_str(&format!(
                "source {:?} {:?}\n",
                source.unwrap_or_default(),
                content.unwrap_or_default()
            ));
        }
        let names: Vec<&str> = map.get_names().collect();
        let mut mappings: Vec<String> = map
            .get_tokens()
            .map(|token| {
                let generated = at
                    .get(&(token.get_dst_line(), token.get_dst_col()))
                    .map(|index| match &self.tokens[*index] {
                        (_, Some(name)) => name.clone(),
                        (span, None) => {
                            self.source[span.start as usize..span.end as usize].to_owned()
                        }
                    })
                    .unwrap_or_default();
                let name = token
                    .get_name_id()
                    .and_then(|id| names.get(id as usize))
                    .map(|name| match generated_base(name) {
                        // A generated name in `names` is the one at its position.
                        Some(_) => generated.clone(),
                        None => (*name).to_owned(),
                    })
                    .unwrap_or_default();
                format!(
                    "{:?}\t{}\t{}\t{name}\t{generated:?}",
                    token.get_source_id(),
                    token.get_src_line(),
                    token.get_src_col()
                )
            })
            .collect();
        mappings.sort();
        for mapping in mappings {
            out.push_str(&mapping);
            out.push('\n');
        }
        Some(out)
    }
}

fn prelude(program: &Program) -> Prelude {
    let mut prelude = Prelude::default();
    for statement in &program.body {
        match statement {
            Statement::ImportDeclaration(import)
                if import.specifiers.as_ref().is_some_and(|specifiers| {
                    !specifiers.is_empty()
                        && specifiers.iter().all(|specifier| {
                            let local = match specifier {
                                ImportDeclarationSpecifier::ImportSpecifier(s) => &s.local,
                                ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => &s.local,
                                ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => &s.local,
                            };
                            local.name.starts_with("_$")
                        })
                }) =>
            {
                prelude.imports.push(import.span);
            }
            Statement::VariableDeclaration(declaration) if constant_declaration(declaration) => {
                prelude.constants.push((
                    declaration.span,
                    declaration.declarations.iter().map(|d| d.span).collect(),
                ));
            }
            Statement::ExpressionStatement(statement) => {
                if let Expression::CallExpression(call) = &statement.expression
                    && let Expression::Identifier(callee) = &call.callee
                    && callee.name.starts_with("_$")
                    && callee.name.ends_with("delegateEvents")
                    && let Some(Expression::ArrayExpression(array)) =
                        call.arguments.first().and_then(|a| a.as_expression())
                    && array
                        .elements
                        .iter()
                        .all(|e| matches!(e, ArrayExpressionElement::StringLiteral(_)))
                {
                    prelude.delegated.push((
                        array.span,
                        array.elements.iter().map(|e| e.span()).collect(),
                    ));
                }
            }
            _ => {}
        }
    }
    let mut bare = BareVars::default();
    bare.visit_program(program);
    prelude.bare = bare.0;
    prelude
}

/// Every declarator binds a generated name.
fn generated_declarators(declaration: &VariableDeclaration) -> bool {
    declaration.kind == VariableDeclarationKind::Var
        && declaration.declarations.iter().all(|declarator| {
            matches!(&declarator.id, BindingPattern::BindingIdentifier(id)
                if generated_base(&id.name).is_some())
        })
}

/// A top-level `var` of generated names whose values are constants: templates
/// (`_$template(\`…\`)`, `["<p>", "</p>"]`) and marks (`Symbol()`). Their initializers name no
/// binding but helpers and `Symbol`, so their order cannot be observed.
fn constant_declaration(declaration: &VariableDeclaration) -> bool {
    generated_declarators(declaration)
        && declaration.declarations.iter().all(|declarator| {
            declarator.init.as_ref().is_some_and(|init| {
                let mut names = Names::default();
                names.visit_expression(init);
                names
                    .0
                    .iter()
                    .all(|name| name.starts_with("_$") || name == "Symbol")
            })
        })
}

/// The identifiers an expression reads.
#[derive(Default)]
struct Names(Vec<String>);

impl<'a> Visit<'a> for Names {
    fn visit_identifier_reference(&mut self, it: &oxc_ast::ast::IdentifierReference<'a>) {
        self.0.push(it.name.to_string());
    }
    fn visit_this_expression(&mut self, _: &oxc_ast::ast::ThisExpression) {
        self.0.push("this".to_owned());
    }
}

/// `var` lists of generated names without initializers, anywhere.
#[derive(Default)]
struct BareVars(Vec<Vec<Span>>);

impl<'a> Visit<'a> for BareVars {
    fn visit_variable_declaration(&mut self, it: &VariableDeclaration<'a>) {
        if generated_declarators(it) && it.declarations.iter().all(|d| d.init.is_none()) {
            self.0
                .push(it.declarations.iter().map(|d| d.span).collect());
        }
        walk::walk_variable_declaration(self, it);
    }
}

/// A compiler whose outcomes are compared in canonical form (`solid-diff --canonical`).
pub struct Canonicalized<'a>(pub &'a dyn Compiler);

impl Compiler for Canonicalized<'_> {
    fn name(&self) -> &'static str {
        match self.0.name() {
            "rebuilt" => "rebuilt (canonical)",
            _ => "canonical",
        }
    }

    fn run(&self, task: &Task, input: &Input) -> Outcome {
        canonical(&self.0.run(task, input), &input.filename)
    }
}
