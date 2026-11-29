// Roots nested in a component's props and children: a getter's `return` of one (its temps in
// the getter), callbacks (an expression arrow made a block), inline conditions.
import { For } from "solid-js";
declare const Comp: any, l: any, x: any, y: any, z: any;
export function props() {
  return <Comp a={<b>{x()}</b>} c={y()} r={() => <i>{x()}</i>}>{z() && <i>{z()}</i>}</Comp>;
}
export function callback() {
  return <For each={l}>{(i: any) => <li>{i.n}</li>}</For>;
}
export function blockCallback() {
  return <For each={l}>{(i: any) => { const v = <li>{i.n}</li>; return v; }}</For>;
}
export function inElement() {
  return <div><Comp render={() => <p>{x()}</p>} /></div>;
}
