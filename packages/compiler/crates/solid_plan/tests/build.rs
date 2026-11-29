use oxc_allocator::Allocator;
use solid_kernel::Document;
use solid_plan::{
    AttrSlot, Callee, ComponentChild, ComponentRef, Confident, EmitOrder, FragmentChild, Hole,
    InlineValue, NestedOrder, Phase, PlanNode, PlanOptions, Plans, PropEntry, PropForm, Root,
    RootKey, RootSite, Unsupported, build, emit_order,
};
use solid_semantic::{Needs, Options, StaticValue, analyze};

const BUILT_INS: [&str; 2] = ["For", "Show"];

fn plans(source: &str) -> Result<Plans, Unsupported> {
    plans_with(source, None)
}

/// With `For` and `Show` as built-ins, `lowerShow` on when `lower_show` names the module.
fn plans_with(source: &str, lower_show: Option<&str>) -> Result<Plans, Unsupported> {
    let allocator = Allocator::default();
    let module = solid_syntax::parse(&allocator, &Document::new(source, "t.tsx")).unwrap();
    let facts = analyze(
        &module,
        Needs::STATIC_VALUES | Needs::JSX | Needs::BUILTIN_SHADOWING,
        &Options {
            built_ins: &BUILT_INS,
            ..Options::default()
        },
    );
    let built_ins: Vec<String> = BUILT_INS.iter().map(|name| (*name).to_owned()).collect();
    let options = PlanOptions {
        wrap_conditionals: true,
        built_ins: &built_ins,
        lower_show,
    };
    build(&module, &facts, &options)
}

fn reason(source: &str) -> &'static str {
    plans(source).unwrap_err().reason
}

struct NoNested;
impl NestedOrder for NoNested {
    fn nested_order(&self, _: &Root, _: &Plans) -> Vec<(RootKey, Phase)> {
        Vec::new()
    }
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
    let EmitOrder(order) = emit_order(&plans, &NoNested);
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
            PlanNode::Text(text) => format!("text {text:?}"),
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
fn anything_dynamic_is_unsupported() {
    assert_eq!(reason("const a = <A render={<b />} />;"), "nested root");
    assert_eq!(reason("const a = <A>{x && <b />}</A>;"), "nested root");
    assert_eq!(reason("const a = <A><this.B /></A>;"), "this in a root");
    assert_eq!(
        reason("const a = <A>{/* c8 ignore next */}</A>;"),
        "coverage pragma"
    );
    assert_eq!(
        reason("class K { x = () => <></>; }"),
        "fragment class arrow"
    );
    assert_eq!(reason("const a = <p>{f() && <b />}</p>;"), "nested root");
    assert_eq!(
        reason("function f() { return <p>{this.x}</p>; }"),
        "this in a root"
    );
    assert_eq!(
        reason("const a = <p title={{ a: 1 }} />;"),
        "object attribute"
    );
    assert_eq!(reason("const a = <p {...x} />;"), "spread attribute");
    assert_eq!(
        reason("const a = <p classList={{}} />;"),
        "removed 1.x attribute"
    );
    assert_eq!(
        reason("const a = <p children=\"x\" />;"),
        "children attribute"
    );
    assert_eq!(
        reason("class K { x = () => use(<p />); }"),
        "JSX in a class property arrow"
    );
    assert_eq!(
        reason("class K { [(<p />).x] = 1; }"),
        "JSX in a class property key"
    );
}

fn component(plans: &Plans) -> &solid_plan::Component {
    match &plans.root(plans.top_level[0]).node {
        PlanNode::Component(component) => component,
        _ => unreachable!(),
    }
}

#[test]
fn component_callees_alias_unshadowed_built_ins() {
    let callee = |source| match &component(&plans(source).unwrap()).callee {
        Callee::BuiltIn(name) => format!("built-in {name}"),
        Callee::Identifier(name) => format!("identifier {name}"),
        Callee::Member { property, .. } => format!("member {property}"),
        Callee::This(_) => "this".to_owned(),
    };
    assert_eq!(callee("<For />;"), "built-in For");
    assert_eq!(callee("const For = 1; <For />;"), "identifier For");
    assert_eq!(callee("<Other />;"), "identifier Other");
    assert_eq!(callee("<For.Item />;"), "member Item");
    assert_eq!(callee("class K { m() { return <this />; } }"), "this");
    assert_eq!(component(&plans("<Ui.A.B />;").unwrap()).label, "Ui.A.B");
}

#[test]
fn show_is_refused_only_while_it_is_lowered() {
    let source = r#"import { Show as S } from "solid-js"; <S when={x} />;"#;
    assert_eq!(
        plans_with(source, Some("@solidjs/web")).unwrap_err().reason,
        "Show lowering"
    );
    assert!(plans_with(source, None).is_ok());
    assert_eq!(
        plans_with("<Show when={x} />;", Some("@solidjs/web"))
            .unwrap_err()
            .reason,
        "Show lowering"
    );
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
                [] => None,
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
