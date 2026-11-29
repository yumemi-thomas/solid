import { createMemo, createOptimisticStore, createProjection, createSignal, createStore, For, Show } from "solid-js";

// `<Show>` callback children lowered to their body, each `u()` a copy of `when`.
declare const Card: (props: any) => any, save: (x: any) => void;
const [user, setUser] = createSignal<{ name: string; items: string[] } | undefined>();
const total = createMemo(() => 1);
const [state] = createStore({ user: { name: "a" }, list: [] as string[] });
const view = createProjection(() => ({ id: 1 }));
const [draft] = createOptimisticStore({ text: "" });
export const element = <div><Show when={user()}>{(u) => <b title={u().name}>{u().name}</b>}</Show></div>;
export const hole = <p><Show when={user()}>{(u) => <i>{u()}</i>}</Show></p>;
export const attribute = <p><Show when={total()}>{(t) => <i data-total={t()} class={t()} />}</Show></p>;
export const prop = <p><Show when={user()} fallback="none">{(u) => <Card user={u()} name={u().name} />}</Show></p>;
export const nested = <ul><Show when={user()}>{(u) => <li>{u().items.map((item) => <span>{item}{u().name}</span>)}</li>}</Show></ul>;
export const fragment = <div><Show when={user()}>{(u) => <><b>{u().name}</b>text</>}</Show></div>;
export const emptyFragment = <div><Show when={user()}>{(u) => <></>}</Show></div>;
export const component = <div><Show when={user()}>{(u) => <Card>{u().name}</Card>}</Show></div>;
export const inFragment = <><Show when={user()}>{(u) => <b>{u().name}</b>}</Show></>;
export const soleChild = <Card><Show when={user()}>{(u) => <b>{u().name}</b>}</Show></Card>;
export const expression = () => <Show when={user()}>{(u) => <b>{u().name}</b>}</Show>;
export function returned() {
  return <Show when={user()} fallback={<i>no</i>}>{(u) => <b onClick={() => save(u())}>{u().name}</b>}</Show>;
}
export const store = <p><Show when={state.user}>{(u) => <b>{u().name}{`${u().name}!`}{f(u())}</b>}</Show></p>;
export const projection = <p><Show when={view.id}>{(v) => <b>{v() + 1}</b>}</Show></p>;
export const optimistic = <p><Show when={draft.text}>{(d) => <b>{d().length}</b>}</Show></p>;
export const logical = <p><Show when={user() && total()}>{(u) => <b>{u().toString()}</b>}</Show></p>;
export const inner = <div><Show when={user()}>{(u) => <Show when={total()}>{(t) => <b>{u().name}{t()}</b>}</Show>}</Show></div>;
export const keptInner = <div><Show when={user()}>{(u) => <Show when={u().name}>{(n) => <b>{n}</b>}</Show>}</Show></div>;
export const list = <ul><For each={state.list}>{(item) => <Show when={user()}>{(u) => <li>{item}{u().name}</li>}</Show>}</For></ul>;
declare function f(x: any): any;
