//! Nothing in the JSX transform finds a node by its span: a module whose every span is cleared
//! (as a generated TSRX node's is) compiles to the same code. The traversal's pruning and root
//! keys, the DOM splicer's nested roots, SSR's `<Show>` callback bodies and the `this` prefilter
//! all go by node ids.

use oxc_allocator::Allocator;
use oxc_ast_visit::VisitMut;
use oxc_span::{SPAN, Span};
use solid_compile::{
    DomOptions, DynamicOptions, Generate, SsrOptions, TransformOptions, Transformed,
    UniversalOptions, transform_module,
};
use solid_kernel::Document;

struct ClearSpans;

impl<'a> VisitMut<'a> for ClearSpans {
    fn visit_span(&mut self, span: &mut Span) {
        *span = SPAN;
    }
}

fn compile(source: &str, generate: Generate<'_>, clear: bool) -> String {
    let allocator = Allocator::default();
    let document = Document::new(source, "input.tsx");
    let mut module = solid_syntax::parse(&allocator, &document).expect("parses");
    if clear {
        ClearSpans.visit_program(&mut module.program);
    }
    let built_ins = solid_compile::default_built_ins();
    let options = TransformOptions {
        filename: Some("input.tsx"),
        require_import_source: None,
        tsrx: false,
        source_map: false,
        static_marker: "@static",
        built_ins: &built_ins,
        lower_show: true,
        generate,
        passes: Default::default(),
    };
    match transform_module(&allocator, module, &options) {
        Ok(Transformed::Output(output)) => output.code,
        Ok(Transformed::Unsupported(unsupported)) => panic!("refused: {unsupported:?}"),
        Err(error) => panic!("error: {}", error.message),
    }
}

fn dom() -> DomOptions<'static> {
    DomOptions {
        module_name: "@solidjs/web",
        hydratable: false,
        context_to_custom_elements: true,
        omit_quotes: true,
        omit_attribute_spacing: true,
        inline_styles: true,
        omit_nested_closing_tags: false,
        omit_last_closing_tag: true,
        validate: true,
        wrap_conditionals: true,
        effect_wrapper: Some("effect"),
        dev: false,
        delegate_events: true,
        delegated_events: &[],
        memo_wrapper: Some("memo"),
        binding_names: false,
        location_base: None,
        component_names: false,
    }
}

fn modes(elements: &[String]) -> Vec<(&'static str, Generate<'_>)> {
    let universal = UniversalOptions {
        module_name: "r-custom",
        effect_wrapper: Some("effect"),
        memo_wrapper: Some("memo"),
        wrap_conditionals: true,
    };
    vec![
        ("dom", Generate::Dom(dom())),
        (
            "ssr",
            Generate::Ssr(SsrOptions {
                module_name: "@solidjs/web",
                hydratable: false,
                validate: true,
                wrap_conditionals: true,
                memo_wrapper: Some("memo"),
                component_names: false,
                location_base: None,
                // Its sites are keyed by span, as legacy's are.
                hoist_props: false,
                dev: false,
            }),
        ),
        ("universal", Generate::Universal(universal)),
        (
            "dynamic",
            Generate::Dynamic(DynamicOptions {
                dom: dom(),
                module_name: "r-custom",
                elements,
            }),
        ),
    ]
}

/// Nested roots in holes, attributes, components, callbacks, functions and statements, a
/// lowered `<Show>` with a callback child, a `this` capture, a universal element a DOM
/// component child leaves raw, and a bound `<select value>` (SSR leaves out that attribute
/// alone).
const SOURCE: &str = r#"
import { Show, For, createSignal } from "solid-js";
import { store } from "./s";

const [user] = createSignal();
export const callback = (
  <main>
    <Show when={user()}>{u => <em>{u().name}</em>}</Show>
  </main>
);

export class View {
  render() {
    return (
      <div title={store.t} onClick={() => this.go()}>
        {store.on ? <span>{store.a}</span> : <b />}
        <Comp header={<i>{store.h}</i>}>
          <p>{store.p}</p>
          <mesh scale={store.s} />
        </Comp>
        <For each={store.list}>{item => <li>{item.name}</li>}</For>
        <Show when={user()}>{v => <em>{v().name}</em>}</Show>
        <Show when={store.on} fallback={<s />}>
          <u>{store.u}</u>
        </Show>
      </div>
    );
  }
}

export function List() {
  const header = <header>{store.title}</header>;
  return (
    <section>
      {header}
      {store.items.map(item => <article>{item}</article>)}
      <select title="t" disabled value={store.v}>
        <option value="a">a</option>
      </select>
    </section>
  );
}
"#;

#[test]
fn a_module_without_spans_compiles_the_same() {
    let elements: Vec<String> = [
        "div", "span", "b", "i", "p", "li", "em", "header", "section", "article", "main", "s", "u",
        "select", "option",
    ]
    .iter()
    .map(|tag| (*tag).to_owned())
    .collect();
    for (name, generate) in modes(&elements) {
        let with_spans = compile(SOURCE, clone(&generate), false);
        let without = compile(SOURCE, generate, true);
        // Every `<Show>` is lowered to its ternary.
        assert!(
            !with_spans.contains("_$createComponent(Show"),
            "{name}: {with_spans}"
        );
        assert_eq!(with_spans, without, "{name}");
    }
}

fn clone<'o>(generate: &Generate<'o>) -> Generate<'o> {
    match generate {
        Generate::Dom(dom) => Generate::Dom(DomOptions { ..*dom }),
        Generate::Ssr(ssr) => Generate::Ssr(SsrOptions { ..*ssr }),
        Generate::Universal(universal) => Generate::Universal(*universal),
        Generate::Dynamic(dynamic) => Generate::Dynamic(DynamicOptions {
            dom: DomOptions { ..dynamic.dom },
            ..*dynamic
        }),
    }
}
