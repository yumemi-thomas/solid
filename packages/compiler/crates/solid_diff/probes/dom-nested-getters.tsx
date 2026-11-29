import { store } from "./s";

// A root a generated function returns is lowered with its setup in that function's body.
export const a = (
  <Comp
    render={<p>{store.a}</p>}
    other={<i />}
    inline={(() => <b>{store.b}</b>)()}
    block={(() => {
      const label = <em>{store.c}</em>;
      return <span>{label}</span>;
    })()}
    cond={store.d ? <u>{store.e}</u> : <s />}
    {...store.f}
  >
    {<section>{store.g}</section>}
  </Comp>
);
export const b = (
  <Comp>
    {<header>{store.h}</header>}
    text
    {store.i ? <nav /> : null}
    <footer>{store.j}</footer>
  </Comp>
);
export const c = (
  <>
    {<div>{store.k}</div>}
    {store.l && <aside>{store.m}</aside>}
    {store.n()}
  </>
);
export function d() {
  return <>{<main>{store.o}</main>}</>;
}
export const e = <Comp>{<p />}</Comp>;
