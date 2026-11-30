// A `<Show>` callback whose `when` reads bindings that fold to nothing (a parameter, an
// uninitialized `let`), not shadowed in the callback: its copies fold nowhere in the body.
import { For, Show } from "solid-js";
declare const store: any;
declare function fmt(x: any): string;
let pending: any;
export const plus = (
  <For each={store.list}>{(child) => <Show when={child}>{(c) => <b>{c() + 1}</b>}</Show>}</For>
);
export const template = (
  <For each={store.list}>{(child) => <Show when={child}>{(c) => <b title={`x${c()}`} />}</Show>}</For>
);
export const member = (
  <For each={store.list}>{(child) => <Show when={child}>{(c) => <b>{c().name}</b>}</Show>}</For>
);
export const argument = (
  <For each={store.list}>{(child) => <Show when={child}>{(c) => <b>{fmt(c())}</b>}</Show>}</For>
);
export const logical = (
  <For each={store.list}>{(a, i) => <Show when={a && i}>{(c) => <b>{c().x}</b>}</Show>}</For>
);
export const uninitialized = <Show when={pending}>{(c) => <b>{c().x}</b>}</Show>;
export function Params(props: any, extra: any) {
  return <Show when={extra}>{(c) => <i class={`k${c()}`}>{c().label}</i>}</Show>;
}
