// A `<Show>` callback whose `u()` is a component prop's whole value, under a `when` of any shape:
// the copy of `when` is a static prop or a getter as it classifies (a `<For>` parameter, a
// member read, a call with arguments), as legacy writes it.
import { For, Show } from "solid-js";
declare const store: any;
declare function pick(x: any): any;
declare function Tree(props: any): any;
export const param = (
  <For each={store.list}>
    {(child, index) => (
      <Show when={child}>
        {(current) => <Tree node={current()} label={index()} other={current().name} />}
      </Show>
    )}
  </For>
);
export const member = <Show when={store.user}>{(u) => <Tree node={u()} />}</Show>;
export const call = <Show when={pick(store.a)}>{(u) => <Tree node={u()} />}</Show>;
export const nested = (
  <div>
    <Show when={store.user} fallback={<i />}>
      {(u) => (
        <section>
          <Tree node={u()} />
          <span>{u().name}</span>
        </section>
      )}
    </Show>
  </div>
);
export function Rows(props: { rows: any[] }) {
  return (
    <For each={props.rows}>{(row) => <Show when={row.data}>{(d) => <Tree node={d()} />}</Show>}</For>
  );
}
