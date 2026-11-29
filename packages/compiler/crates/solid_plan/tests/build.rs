use oxc_allocator::Allocator;
use solid_kernel::Document;
use solid_plan::{
    AttrSlot, Confident, EmitOrder, InlineValue, NestedOrder, Phase, PlanNode, PlanOptions, Plans,
    Root, RootKey, RootSite, Unsupported, build, emit_order,
};
use solid_semantic::{Needs, Options, StaticValue, analyze};

fn plans(source: &str) -> Result<Plans, Unsupported> {
    let allocator = Allocator::default();
    let module = solid_syntax::parse(&allocator, &Document::new(source, "t.tsx")).unwrap();
    let facts = analyze(
        &module,
        Needs::STATIC_VALUES | Needs::JSX,
        &Options::default(),
    );
    build(&module, &facts, &PlanOptions::default())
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
    assert_eq!(reason("const a = <A />;"), "component");
    assert_eq!(reason("const a = <></>;"), "fragment");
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
