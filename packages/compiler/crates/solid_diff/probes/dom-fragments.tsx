import { store, Inner } from "./f";

export const empty = <></>;
export const text = <>text &amp; more</>;
export const one = <><p>{store.a}</p></>;
export const oneStatic = <><p>x</p></>;
export const many = (
  <>
    text
    {"s"}
    {store.a}
    {store.on ? store.a : store.b}
    {store.on && store.a}
    {store.fn()}
    {fnCall()}
    {store.x.y()}
    {...store.list}
    {...[1, 2]}
    <p>static</p>
    <p>{store.p}</p>
    <Inner />
    <Inner ref={store.ref()} />
    <>
      <b>{store.b}</b>
      nested
    </>
  </>
);
export const marked = <>{/*@static*/ store.m}x</>;
function fnCall() {
  return 1;
}
const v = <>{store.v}</>;
export function r() {
  return <><i>{store.i}</i></>;
}
export class K {
  f = <><i>{store.k}</i>k</>;
}
export { v };
