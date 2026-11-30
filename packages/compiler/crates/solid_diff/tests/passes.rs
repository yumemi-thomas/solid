//! `transform` with `passes` against the Vite chain, on the committed inputs (`solid-diff
//! --passes` adds the fetched corpus).

use solid_diff::passes::{Verdict, compare};
use solid_diff::{Input, InputKind};

fn input(filename: &str, source: &str) -> Input {
    Input {
        path: filename.into(),
        kind: InputKind::of(filename),
        filename: filename.to_owned(),
        source: source.to_owned(),
    }
}

#[test]
fn one_call_matches_the_chain_on_every_committed_input() {
    let inputs: Vec<Input> = solid_diff::inputs::discover()
        .into_iter()
        .filter(|input| !input.in_corpus() && input.kind != InputKind::Script)
        .collect();
    assert!(inputs.len() > 1000, "found {} inputs", inputs.len());
    let unexplained: Vec<String> = inputs
        .iter()
        .flat_map(|input| [false, true].map(|ssr| (input, ssr)))
        .filter_map(|(input, ssr)| {
            let verdict = compare(input, ssr).verdict;
            (!verdict.explained()).then(|| format!("{} (ssr: {ssr}): {verdict:?}", input.key()))
        })
        .collect();
    assert!(unexplained.is_empty(), "{unexplained:#?}");
}

/// Refresh hoists `F` above `declare const r`: when the JSX pass reaches F's root, legacy has
/// not learned `r` yet, and checks at run time whether it is a function. The JSX facts must
/// come from the tree refresh left; from the untouched tree they would call `r` a constant.
#[test]
fn the_jsx_pass_sees_the_declarations_refresh_moved() {
    let source = "declare const r: any;\n\
                  export function F() {\n  return <section>{<i ref={r} />}</section>;\n}\n";
    let compared = compare(&input("hoisted.tsx", source), false);
    assert_eq!(compared.single.code, compared.chained.outcome.code);
    assert!(
        compared
            .single
            .code
            .contains("typeof _ref$ === \"function\""),
        "{}",
        compared.single.code
    );
}

/// The chain's refresh print drops a `/*@static*/` marker inside a JSX expression container,
/// so the chain compiles the expression as dynamic; the one call honors it, as `transform`
/// alone does.
#[test]
fn the_one_call_keeps_static_markers_the_chain_drops() {
    let source = "export const App = (props: { ready: boolean }) => (\n  \
                  <view>{props.ready ? /*@static*/ <>a{\"b\"}</> : null}</view>\n);\n";
    let compared = compare(&input("marked.tsx", source), false);
    assert_eq!(compared.verdict, Verdict::StaticMarker);
    assert!(!compared.chained.passed.contains("@static"));
    // Marked static, the condition is read once: no memo around it.
    assert!(
        compared.chained.outcome.code.contains("_$memo("),
        "{}",
        compared.chained.outcome.code
    );
    assert!(
        !compared.single.code.contains("_$memo("),
        "{}",
        compared.single.code
    );
}
