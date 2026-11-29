use oxc_allocator::Allocator;
use oxc_ast::AstKind;
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use solid_kernel::Document;
use solid_semantic::{Needs, Options, analyze};

/// `(text, with_tags, without_tags)` for every recorded node, in visit order.
fn answers(source: &str) -> Vec<(String, bool, bool)> {
    let allocator = Allocator::default();
    let document = Document::new(source, "test.tsx");
    let module = solid_syntax::parse(&allocator, &document).unwrap();
    let facts = analyze(&module, Needs::JSX, &Options::default());
    struct Walk<'f>(
        &'f solid_semantic::JsxFacts,
        &'f str,
        Vec<(String, bool, bool)>,
    );
    impl<'a> Visit<'a> for Walk<'_> {
        fn enter_node(&mut self, kind: AstKind<'a>) {
            if let Some(d) = self.0.get(kind.node_id()) {
                let s = kind.span();
                self.2.push((
                    self.1[s.start as usize..s.end as usize].to_owned(),
                    d.with_tags,
                    d.without_tags,
                ));
            }
        }
    }
    let mut walk = Walk(facts.jsx(), source, Vec::new());
    walk.visit_program(&module.program);
    walk.2
}

fn answer(source: &str, text: &str) -> (bool, bool) {
    let all = answers(source);
    all.iter()
        .find(|(t, ..)| t == text)
        .map(|(_, a, b)| (*a, *b))
        .unwrap_or_else(|| panic!("no fact for `{text}` in {all:?}"))
}

#[test]
fn calls_are_dynamic() {
    assert_eq!(
        answer("const a = <span>{expr()}</span>;", "expr()"),
        (true, true)
    );
}

#[test]
fn member_access_spread_and_in_are_dynamic() {
    assert_eq!(
        answer("<a title={props.title} />", "props.title"),
        (true, true)
    );
    assert_eq!(
        answer("<a list={[...items]} />", "[...items]"),
        (true, true)
    );
    assert_eq!(answer("<a on={\"k\" in o} />", "\"k\" in o"), (true, true));
    assert_eq!(answer("<a n={count + 1} />", "count + 1"), (false, false));
}

#[test]
fn functions_are_never_dynamic() {
    assert_eq!(
        answer("<a onClick={() => props.go()} />", "() => props.go()"),
        (false, false)
    );
    assert_eq!(
        answer("<a v={x || (() => y())} />", "x || (() => y())"),
        (false, false)
    );
}

#[test]
fn nested_jsx_counts_only_when_tags_are_checked() {
    assert_eq!(
        answer("<a>{cond && <b />}</a>", "cond && <b />"),
        (true, false)
    );
    assert_eq!(
        answer("<a>{cond && <b>{f()}</b>}</a>", "cond && <b>{f()}</b>"),
        (true, false)
    );
    // Asked about directly, a JSX root's own attributes and children decide without tags.
    assert_eq!(answer("<a>{f()}</a>", "<a>{f()}</a>"), (true, true));
    assert_eq!(answer("<a>{x}</a>", "<a>{x}</a>"), (true, false));
    assert_eq!(answer("const e = <></>;", "<></>"), (false, false));
}

#[test]
fn namespace_members_are_static_at_the_top() {
    let source = "import * as ns from \"m\"; <a v={ns.value} w={ns[k]} x={ns[f()]} y={ns.a.b} />";
    assert_eq!(answer(source, "ns.value"), (false, false));
    assert_eq!(answer(source, "ns[k]"), (false, false));
    assert_eq!(answer(source, "ns[f()]"), (true, true));
    // Only the top member is exempt.
    assert_eq!(answer(source, "ns.a.b"), (true, true));
    // A shadowing binding is not the namespace.
    let shadowed = "import * as ns from \"m\"; function f(ns) { return <a v={ns.value} />; }";
    assert_eq!(answer(shadowed, "ns.value"), (true, true));
}

#[test]
fn the_static_marker_is_the_first_comment_before_the_expression() {
    let marked = |source: &str, text: &str| {
        let allocator = Allocator::default();
        let document = Document::new(source, "test.tsx");
        let module = solid_syntax::parse(&allocator, &document).unwrap();
        let start = source.find(text).unwrap() as u32;
        module.is_marked(start, "@static")
    };
    assert!(marked("<a>{/*@static*/ f()}</a>", "f()"));
    assert!(marked("<a>{/* @static */ (f())}</a>", "f()"));
    assert!(marked("<a>{/*@static*/ /* other */ f()}</a>", "f()"));
    assert!(!marked("<a>{/* other */ /*@static*/ f()}</a>", "f()"));
    assert!(!marked("<a>{f()}</a>", "f()"));
    assert!(!marked("/*@static*/ x; <a>{f()}</a>", "f()"));
}
