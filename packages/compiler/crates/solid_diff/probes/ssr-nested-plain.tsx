// Nested roots, `<Show>` and `this` without props getters: compiled whether `hoistProps` is on
// or off.
import { Show } from "solid-js";
declare const list: any, a: any, x: any, y: any;
export function holes() {
  const v = <div>{a() ? <b>{x()}</b> : <i />}{list.map((i: any) => <li>{i}</li>)}</div>;
  return v;
}
export function show() {
  return <div><Show when={a()} fallback={<i>no</i>}><b>{x()}</b></Show></div>;
}
export const fragment = () => <><Show when={a()}><b /></Show>{a() && <p>{y}</p>}</>;
export const wrapped = <div title={this.x}>{<i>{y}</i>}</div>;
export function captured(this: any) {
  return <div title={this.x}>{y()}</div>;
}
