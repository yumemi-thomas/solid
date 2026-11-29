// A lowered `<Show>`: its ternary in a hole (its test memoized in a `_c$`), in a fragment and as
// a component's child (inline), its consequent the children's fragment, built where the output
// puts it (a fragment of one native element escapes itself), its fallback a root of its own.
import { Show } from "solid-js";
declare const Comp: any, a: any, x: any, y: any;
export function inElement() {
  return <div><Show when={a()} fallback={<i>no</i>}><b>{x()}</b></Show></div>;
}
export function text() {
  return <div><Show when={a()}>text {y}</Show></div>;
}
export function inFragment() {
  return <><Show when={a()}><b /></Show></>;
}
export function inComponent() {
  return <Comp><Show when={a()}><b>{x()}</b></Show></Comp>;
}
export function empty() {
  return <div><Show when={a()} /></div>;
}
export function nested() {
  return <div><Show when={a()}><Show when={x()}><b>{y}</b></Show></Show></div>;
}
