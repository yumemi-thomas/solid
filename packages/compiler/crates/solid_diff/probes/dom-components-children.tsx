import { store, list, Inner } from "./c";

export const text = <Comp>plain &amp; text &nbsp; &copy</Comp>;
export const stat = <Comp>{"s"}</Comp>;
export const ident = <Comp>{list}</Comp>;
export const dyn = <Comp>{store.a}</Comp>;
export const cond = <Comp>{store.on ? store.a : "b"}</Comp>;
export const and = <Comp>{store.on && store.a}</Comp>;
export const call = <Comp>{store.fn()}</Comp>;
export const fn = <Comp>{() => store.a}</Comp>;
export const spread = <Comp>{...list}</Comp>;
export const spreadDyn = <Comp>{...store.list}</Comp>;
export const el = <Comp><p>static</p></Comp>;
export const elSetup = <Comp><p class={store.c}>{store.a}</p></Comp>;
export const comp = <Comp><Inner a={store.a} /></Comp>;
export const frag = <Comp><><p>{store.a}</p></></Comp>;
export const fragMany = <Comp><>a{store.b}</></Comp>;
export const fragEmpty = <Comp><></></Comp>;
export const fragFrag = <Comp><><><i>{store.i}</i></></></Comp>;
export const many = (
  <Comp>
    text
    {"s"}
    {store.a}
    {store.on ? store.a : store.b}
    {...store.list}
    {...list}
    <p>static</p>
    <p>{store.p}</p>
    <Inner />
    <Inner ref={store.fn()} />
    <><b>{store.b}</b></>
    <>x{store.y}</>
  </Comp>
);
export const marked = <Comp>{/*@static*/ store.m}</Comp>;
export const nested = (
  <Comp>
    <div>
      <Inner>{store.deep}</Inner>
      <span>{store.s}</span>
    </div>
  </Comp>
);
export const empty = <Comp>{}</Comp>;
