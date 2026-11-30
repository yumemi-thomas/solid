import { createMemo, createSignal, createStore, For, Show } from "solid-js";
import { Card, Row } from "./ui";
const [user] = createSignal<any>();
const total = createMemo(() => 1);
const [state] = createStore({ user: { name: "" }, list: [] });
export const a = <p><Show when={user()}>{(u) => <Card user={u} name={u().name} />}</Show></p>;
export const b = () => (
  <Show when={state.user} fallback={<i>none</i>}>
    {(u) => (
      <div>
        <Card user={u} />
        <span>{u().name}</span>
        <Row user={u} other={u}>
          <Card user={u} label="x" />
        </Row>
      </div>
    )}
  </Show>
);
export const c = (props) => (
  <section>
    <Show when={total() > 1}>
      {(n) => (
        <>
          <Card n={n} total={total()} />
          <For each={state.list}>{(item) => <Row item={item} n={n} />}</For>
        </>
      )}
    </Show>
  </section>
);
export const d = () => (
  <Show when={user()}>
    {(u) => (
      <Show when={state.user}>
        {(s) => <Card user={u} store={s} name={s().name} />}
      </Show>
    )}
  </Show>
);
export function e(props) {
  const local = props.a;
  return <div>{local}<Show when={user()}>{(u) => <Card user={u} {...props} />}</Show></div>;
}
