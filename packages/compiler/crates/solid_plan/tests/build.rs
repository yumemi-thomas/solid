use oxc_allocator::Allocator;
use solid_kernel::Document;
use solid_plan::{
    AttrSlot, Callee, ComponentChild, ComponentRef, Confident, FragmentChild, Hole, InlineValue,
    PlanNode, PlanOptions, Plans, PropEntry, PropForm, RootKey, RootSite, Unsupported, build,
};
use solid_semantic::{Needs, Options, StaticValue, analyze};

const BUILT_INS: [&str; 2] = ["For", "Show"];

fn plans(source: &str) -> Result<Plans, Unsupported> {
    plans_with(source, None)
}

/// With `For` and `Show` as built-ins, `lowerShow` on when `lower_show` names the module.
fn plans_with(source: &str, lower_show: Option<&str>) -> Result<Plans, Unsupported> {
    let allocator = Allocator::default();
    let mut module = solid_syntax::parse(&allocator, &Document::new(source, "t.tsx")).unwrap();
    solid_syntax::normalize_jsx_attribute_values(&allocator, &mut module.program);
    let facts = analyze(
        &module,
        Needs::STATIC_VALUES | Needs::JSX | Needs::BUILTIN_SHADOWING | Needs::SHOW,
        &Options {
            built_ins: &BUILT_INS,
            lower_show,
            ..Options::default()
        },
    );
    let built_ins: Vec<String> = BUILT_INS.iter().map(|name| (*name).to_owned()).collect();
    let options = PlanOptions {
        wrap_conditionals: true,
        built_ins: &built_ins,
        lower_show,
        universal: false,
        memo_wrapper: true,
        dom_elements: None,
    };
    build(&module, &facts, &options)
}

/// The tags of the roots in the order they are laid out: `Plans::order`.
fn laid_out_tags(source: &str) -> Vec<String> {
    let plans = plans(source).unwrap();
    plans
        .order
        .iter()
        .map(|key| match &plans.root(*key).node {
            PlanNode::Element(element) => element.tag.clone(),
            _ => unreachable!(),
        })
        .collect()
}

#[test]
fn static_roots_plan_their_sites_in_source_order() {
    let plans = plans(
        r#"const a = 1, b = <p />;
        function f() { return <i />; }
        class K { x = <b />; y = () => <u />; }
        use(<s />);"#,
    )
    .unwrap();
    let order = plans.top_level.clone();
    let sites: Vec<_> = order.iter().map(|key| plans.root(*key).site).collect();
    assert!(matches!(sites[0], RootSite::VarInit { declarator: 1, .. }));
    assert!(matches!(sites[1], RootSite::Return { .. }));
    assert!(matches!(sites[2], RootSite::ClassField { .. }));
    assert!(matches!(sites[3], RootSite::ArrowClassField { .. }));
    assert_eq!(sites[4], RootSite::Expression);
    let tags: Vec<_> = order
        .iter()
        .map(|key| match &plans.root(*key).node {
            PlanNode::Element(element) => element.tag.as_str(),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(tags, ["p", "i", "b", "u", "s"]);
}

#[test]
fn values_fold_into_the_plan() {
    let plans = plans(
        r#"const label = "x"; const n = 2;
        const root = <div title={label} tabindex={n * 2} hidden={!0} data-a="&amp;" bare _hk="k">{label}{"!"} text  </div>;"#,
    )
    .unwrap();
    let PlanNode::Element(element) = &plans.root(plans.top_level[0]).node else {
        unreachable!()
    };
    let values: Vec<_> = element
        .attrs
        .iter()
        .map(|slot| match slot {
            AttrSlot::Inline { name, value, .. } => (name.as_str(), value.clone()),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(
        values,
        [
            ("title", InlineValue::Folded(Confident::Str("x".into()))),
            ("tabindex", InlineValue::Folded(Confident::Num(4.0))),
            ("hidden", InlineValue::Folded(Confident::Bool(true))),
            ("data-a", InlineValue::Text("&".into())),
            ("bare", InlineValue::Bare),
        ]
    );
    assert!(element.flags.expression_attrs);
    let children: Vec<_> = element
        .children
        .iter()
        .map(|child| match child {
            PlanNode::Text { value: text, .. } => format!("text {text:?}"),
            PlanNode::Insert(insert) => match &insert.folded {
                Some(StaticValue::String(value)) => format!("value {value:?}"),
                _ => unreachable!(),
            },
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(
        children,
        [r#"value "x""#, r#"value "!""#, r#"text " text ""#]
    );
}

#[test]
fn jsx_anywhere_plans() {
    // Batch 5, C5a-d: with roots laid out in source order, JSX in a declaration pattern, a class
    // property's key or arrow parameters, and a class inside a root are roots like any other.
    plans("const { a = <b /> } = x, c = <p />;").expect("a declaration pattern holding JSX plans");
    plans("const a = <p ref={r[<b />]} />;").expect("a ref holding JSX plans");
    plans("const a = <p>{new (class { x = <b />; })().x}</p>;")
        .expect("a class inside a root plans");
    // A fragment class arrow's `this` is captured like any other root's (simplification step 6).
    let fragment = plans("class K { x = () => <>{this.y}</>; }").expect("planned");
    assert_eq!(fragment.this_capturers.len(), 1);
    // A bare `this` as a ref or handler is the captured value (simplification step 7).
    for source in [
        "const a = <div ref={(this)} />;",
        "function f() { return <A ref={this} />; }",
        "function f() { return <p onClick={[this, 1]} />; }",
    ] {
        let plans = plans(source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
        assert_eq!(plans.this_capturers.len(), 1, "{source}");
    }
    // An object with JSX, a method or an accessor inside is a value, not split.
    for source in [
        "const a = <p title={{ a: <b /> }} />;",
        "const a = <p style={{ a() {} }} />;",
        "const a = <p style={{ a: { get b() { return 1; } } }} />;",
    ] {
        plans(source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
    // A JSX attribute value is the expression container it means.
    plans("const a = <p {...x} title=<b /> />;").expect("planned");
    plans("class K { x = (a = <p />) => <b />; }").expect("a class arrow's parameters plan");
    plans("class K { [(<p />).x] = 1; @d(<i />) y = 2; }").expect("a class key and decorator plan");
}

/// A function's parameters do not see its body: a root there never joins a capture at the top
/// of that body. In a function's own parameters it captures around its value; in an arrow's it
/// belongs to the frame outside the arrow.
#[test]
fn a_root_in_parameters_captures_where_they_see_it() {
    use solid_plan::CaptureSite;
    let sites = |source: &str| -> Vec<(usize, &'static str)> {
        plans(source)
            .unwrap()
            .captures
            .iter()
            .map(|capture| {
                let site = match capture.site {
                    CaptureSite::FunctionTop(_) => "function top",
                    CaptureSite::BeforeStatement(_) => "before statement",
                    CaptureSite::Wrap(_) => "wrap",
                    CaptureSite::ClassArrowBody { .. } => "class arrow body",
                };
                (capture.roots.len(), site)
            })
            .collect()
    };
    assert_eq!(
        sites("function f(a = <b>{this.x}</b>) { return <p>{this.y}</p>; }"),
        [(1, "wrap"), (1, "function top")]
    );
    assert_eq!(
        sites("class K { m(a = <b>{this.x}</b>) { return a; } }"),
        [(1, "wrap")]
    );
    assert_eq!(
        sites("function f() { const g = (a = <b>{this.x}</b>) => <p>{this.y}</p>; return g; }"),
        [(2, "function top")]
    );
    assert_eq!(
        sites("class K { r = (a = <b>{this.x}</b>) => <p>{this.y}</p>; }"),
        [(1, "wrap"), (1, "class arrow body")]
    );
}

fn component(plans: &Plans) -> &solid_plan::Component {
    match &plans.root(plans.top_level[0]).node {
        PlanNode::Component(component) => component,
        _ => unreachable!(),
    }
}

#[test]
fn coverage_pragmas_lead_the_children_getter_they_guard() {
    let pragma = |source: &str| {
        let plans = plans(source).unwrap();
        component(&plans)
            .children_pragma
            .map(|span| &source[span.start as usize..span.end as usize])
            .map(str::to_owned)
    };
    // The run before the first other child, its first comment's span.
    assert_eq!(
        pragma("const a = <A>{/* c8 ignore next */}{/* istanbul ignore next */}<b /></A>;"),
        Some("/* c8 ignore next */".to_owned())
    );
    // A run before a nested component with a getter is that component's; nothing trails.
    assert_eq!(
        pragma("const a = <A>{/* c8 ignore next */}<B>{x.y}</B></A>;"),
        None
    );
    assert_eq!(
        pragma("const a = <A><b />{/* c8 ignore next */}</A>;"),
        None
    );
    assert_eq!(pragma("const a = <A>{/* c8 ignored */}<b /></A>;"), None);
}

#[test]
fn component_callees_alias_unshadowed_built_ins() {
    let callee = |source| match &component(&plans(source).unwrap()).callee {
        Callee::BuiltIn(name) => format!("built-in {name}"),
        Callee::Identifier(name) => format!("identifier {name}"),
        Callee::Member { property, .. } => format!("member {property}"),
        Callee::This { .. } => "this".to_owned(),
        Callee::CapturedThis { .. } => "captured this".to_owned(),
    };
    assert_eq!(callee("<For />;"), "built-in For");
    assert_eq!(callee("const For = 1; <For />;"), "identifier For");
    assert_eq!(callee("<Other />;"), "identifier Other");
    assert_eq!(callee("<For.Item />;"), "member Item");
    assert_eq!(callee("class K { m() { return <this />; } }"), "this");
    // A nested root's own `this` tag is replaced by its parent's pre-pass.
    let nested = plans("class K { m() { return <A render={<this.B />} />; } }").unwrap();
    assert!(nested.roots.values().any(|root| matches!(
        &root.node,
        PlanNode::Component(component) if matches!(
            &component.callee,
            Callee::Member { object, .. } if matches!(**object, Callee::CapturedThis { .. })
        )
    )));
    assert_eq!(nested.this_capturers.len(), 1);
    assert_eq!(component(&plans("<Ui.A.B />;").unwrap()).label, "Ui.A.B");
}

#[test]
fn show_lowers_to_a_ternary_while_lower_show_is_on() {
    let source =
        r#"import { Show as S } from "solid-js"; const a = <S when={x()} fallback={y}><b /></S>;"#;
    let plans = plans_with(source, Some("@solidjs/web")).unwrap();
    // The element becomes `<>{when ? <>children</> : fallback}</>`; the children's fragment is a
    // root nested in it.
    let root = plans.root(plans.top_level[0]);
    let PlanNode::Fragment(fragment) = &root.node else {
        panic!("a fragment: {:?}", root.node);
    };
    let [FragmentChild::Show { ternary, hole, .. }] = fragment.children.as_slice() else {
        panic!("one ternary: {:?}", fragment.children);
    };
    assert!(matches!(hole, Some(Hole::Condition(_))));
    assert!(ternary.fallback.is_some());
    assert_eq!(root.nested, vec![ternary.body.unwrap()]);
    assert!(matches!(
        plans.root(ternary.body.unwrap()).node,
        PlanNode::Fragment(_)
    ));
    // Off, it is a component.
    assert!(matches!(
        plans_with(source, None)
            .unwrap()
            .root(plans.top_level[0])
            .node,
        PlanNode::Component(_)
    ));
    // A callback child lowers to its body when `when` is a plain read (a signal's getter);
    // a member of anything but a store keeps the component, and so does `keyed`.
    let callback = plans_with(
        "import { createSignal } from \"solid-js\"; const [x] = createSignal(); <Show when={x()}>{(u) => <b>{u()}</b>}</Show>;",
        Some("@solidjs/web"),
    )
    .unwrap();
    let body = callback
        .roots
        .keys()
        .find(|key| matches!(key, RootKey::ShowCallbackBody { .. }))
        .copied()
        .expect("the callback's body is a root");
    assert!(matches!(callback.root(body).node, PlanNode::Element(_)));
    assert!(matches!(
        plans_with(
            "<Show when={x.y}>{(u) => <b>{u()}</b>}</Show>;",
            Some("@solidjs/web")
        )
        .unwrap()
        .roots
        .values()
        .next()
        .unwrap()
        .node,
        PlanNode::Component(_)
    ));
    assert!(matches!(
        plans_with("<Show when={x} keyed>x</Show>;", Some("@solidjs/web"))
            .unwrap()
            .roots
            .values()
            .next()
            .unwrap()
            .node,
        PlanNode::Component(_)
    ));
}

#[test]
fn component_props_keep_source_order_and_forms() {
    let plans = plans(
        r#"const k = 1; let v;
        <A bare s="&amp;" n={1} d={x.y} c={x.a ? x.b : 1} i={(() => x.z)()} {...x.p} ref={k} />;
        <A ref={v} />; <A ref={f()} />; <A ref="s" />;"#,
    )
    .unwrap();
    let props: Vec<_> = component(&plans)
        .props
        .iter()
        .map(|prop| match prop {
            PropEntry::Bare { name, .. } => format!("{name} bare"),
            PropEntry::Text { name, value, .. } => format!("{name} {value:?}"),
            PropEntry::Value { name, form, .. } => format!(
                "{name} {}",
                match form {
                    PropForm::Static => "static",
                    PropForm::Getter => "getter",
                    PropForm::Condition(_) => "condition",
                    PropForm::InlinedCall => "inlined",
                }
            ),
            PropEntry::Spread { dynamic, .. } => format!("spread {dynamic}"),
            PropEntry::Ref { kind, .. } => format!("ref {kind:?}"),
        })
        .collect();
    assert_eq!(
        props,
        [
            "bare bare",
            r#"s "&""#,
            "n static",
            "d getter",
            "c condition",
            "i inlined",
            "spread true",
            "ref Direct",
        ]
    );
    let kinds: Vec<_> = plans.top_level[1..]
        .iter()
        .map(|key| match &plans.root(*key).node {
            PlanNode::Component(component) => match component.props.as_slice() {
                [PropEntry::Ref { kind, .. }] => Some(*kind),
                // A string is no ref target: a prop as written, which the DOM drops.
                [prop @ PropEntry::Text { .. }] if prop.is_literal_ref() => None,
                _ => unreachable!(),
            },
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            Some(ComponentRef::Assignable),
            Some(ComponentRef::Call),
            None
        ]
    );
}

#[test]
fn component_and_fragment_children() {
    let plans = plans("<A>a &amp; b{x.y}{1}<p />{...x.l}<></></A>;").unwrap();
    let children: Vec<_> = component(&plans)
        .children
        .iter()
        .map(|child| match child {
            ComponentChild::Text { value, .. } => format!("text {value:?}"),
            ComponentChild::Expression { dynamic, .. } => format!("expression {dynamic}"),
            ComponentChild::Spread { dynamic, .. } => format!("spread {dynamic}"),
            ComponentChild::Node(PlanNode::Element(_)) => "element".to_owned(),
            ComponentChild::Node(PlanNode::Fragment(_)) => "fragment".to_owned(),
            ComponentChild::Node(_) => unreachable!(),
        })
        .collect();
    assert_eq!(
        children,
        [
            r#"text "a & b""#,
            "expression true",
            "expression false",
            "element",
            "spread true",
            "fragment",
        ]
    );
    let plans = plans_ok("<>{x.a}{f()}{x.f()}{x.b ? 1 : 2}{1}</>;");
    let PlanNode::Fragment(fragment) = &plans.root(plans.top_level[0]).node else {
        unreachable!()
    };
    let holes: Vec<_> = fragment
        .children
        .iter()
        .map(|child| match child {
            FragmentChild::Expression { hole, .. } => hole.clone(),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(holes[0], Some(Hole::Thunk));
    assert_eq!(holes[1], Some(Hole::Callee));
    assert_eq!(holes[2], Some(Hole::Thunk));
    assert!(matches!(holes[3], Some(Hole::Condition(_))));
    assert_eq!(holes[4], None);
}

fn plans_ok(source: &str) -> Plans {
    plans(source).unwrap()
}

#[test]
fn nested_roots_are_planned_with_their_parent() {
    let plans = plans("const a = <A render={<b />}>{x && <i>{y ? <u /> : 1}</i>}</A>;").unwrap();
    assert_eq!(plans.top_level.len(), 1);
    assert_eq!(plans.roots.len(), 4);
    let outer = plans.root(plans.top_level[0]);
    assert_eq!(outer.parent, None);
    assert_eq!(outer.nested.len(), 2);
    let inner = plans.root(outer.nested[1]);
    assert_eq!(inner.parent, Some(outer.key));
    assert_eq!(inner.nested.len(), 1);
    assert!(matches!(
        plans.root(inner.nested[0]).site,
        RootSite::Expression
    ));
}

#[test]
fn roots_are_laid_out_in_source_order() {
    // A nested root after the root holding it, before that root's later siblings, wherever the
    // output puts its setup.
    assert_eq!(
        laid_out_tags("use(<div>{<i />}</div>); const c = <p />;"),
        ["div", "i", "p"]
    );
    assert_eq!(
        laid_out_tags("const a = <div>{<i />}</div>; const c = <p />;"),
        ["div", "i", "p"]
    );
    assert_eq!(
        laid_out_tags("use(<div>{<i>{<b />}</i>}</div>, <p>{<s />}</p>);"),
        ["div", "i", "b", "p", "s"]
    );
    assert_eq!(
        laid_out_tags("function f() { const a = <div>{<i />}</div>; return a; } const c = <p />;"),
        ["div", "i", "p"]
    );
    assert_eq!(
        laid_out_tags("const a = <div title={<i />}>{<b />}</div>;"),
        ["div", "i", "b"]
    );
}

/// A removed 1.x attribute is not refused: the element records the first one, left out of its
/// attributes, for the emitter to report where it lowers the element.
#[test]
fn removed_attributes_are_recorded() {
    let plans = plans("const a = <p id=\"a\" on:click={f} classList={{}} />;").unwrap();
    let [key] = plans.top_level[..] else {
        panic!("one root");
    };
    let PlanNode::Element(element) = &plans.root(key).node else {
        panic!("an element");
    };
    let removed = element.removed.as_ref().expect("recorded");
    assert_eq!(removed.key, "on:click");
    assert_eq!((removed.span.start, removed.span.end), (20, 32));
    assert_eq!(element.attrs.len(), 1);
    assert!(removed.message("p").starts_with(
        "`on:click` on <p> uses the `on:` namespace, which was removed in Solid 2.0."
    ));
}
