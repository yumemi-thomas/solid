import { Show, createSignal } from "solid-js";
import { Show as Visible } from "@solidjs/web";
import { store } from "./s";

const [user] = createSignal();
// An expression: `<>{ternary}</>`, with and without a fallback.
export const Root = () => (
  <Show when={user()} fallback={<label>Sign in</label>}>
    <h1>Welcome {store.name}</h1>
  </Show>
);
export const Renamed = () => <Visible when={user()}>renamed</Visible>;
export const Empty = () => <Show when={user()} />;
export function Returned() {
  return <Show when={store.ok}>{store.a}<b /></Show>;
}
export const Static = <Show when={true}>static</Show>;
// In a native element: a hole between its siblings.
export const InElement = (props: { open: boolean; name: string }) => (
  <div>
    <Show when={props.open}>hi {props.name}</Show>
    <span />
    {store.x}
    <Show when={store.y} fallback={store.z ? <i /> : "no"}>
      <u>{store.w}</u>
    </Show>
  </div>
);
// In a fragment, and as a component's sole child.
export const InFragment = () => (
  <>
    <Show when={store.n > 1}>many</Show>
  </>
);
export const Sole = () => (
  <Panel>
    <Show when={store.total}>
      <span>total</span>
    </Show>
  </Panel>
);
// Nested: the inner one is its parent's sole child.
export const Nested = () => (
  <Show when={user()}>
    <Show when={store.user}>
      <label>{store.user.name}</label>
    </Show>
  </Show>
);
// Kept as components.
export const Keyed = () => <Show when={user()} keyed>x</Show>;
export const Siblings = () => (
  <Panel>
    <Show when={user()}>x</Show>
    <label />
  </Panel>
);
export const InExpression = (props: { ok: boolean }) => (
  <div>{props.ok && <Show when={user()}>x</Show>}</div>
);
export const InArrow = () => <div>{() => <Show when={user()}>y</Show>}</div>;
