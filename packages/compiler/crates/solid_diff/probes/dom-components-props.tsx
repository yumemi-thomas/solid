import { store, signal, read } from "./state";

export const a = (
  <Comp
    bare
    text="a &amp; b &#x41;"
    num={1}
    str={"s"}
    ident={read}
    member={store.value}
    call={signal()}
    ternary={store.on ? "yes" : "no"}
    both={store.on ? store.a : store.b}
    and={store.on && store.a}
    bool={store.n > 1 && store.a}
    chain={(store.a && store.b()) || store.c}
    nested={store.on ? (store.x ? store.a : "n") : store.b}
    block={(() => { const v = store.v; return v * 2; })()}
    expression={(() => store.w)()}
    asyncCall={(async () => store.w)()}
    argCall={((n) => n)(store.w)}
    class={store.cls}
    for={store.f}
    default={1}
    data-id={store.id}
    ns:attr="1"
    marked={/*@static*/ store.m}
    fn={() => store.f}
    obj={{ a: store.a }}
    arr={[store.a]}
    tmpl={`t${store.t}`}
  />
);
