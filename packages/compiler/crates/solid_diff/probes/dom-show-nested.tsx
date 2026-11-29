import { Show, For } from "solid-js";
import { store } from "./s";

// Roots inside the children: they belong to the consequent's fragment, lowered with it.
export function List() {
  return (
    <ul>
      <For each={store.items}>
        {(item) => (
          <li>
            <Show when={item.open} fallback={<i>{item.closed}</i>}>
              <b onClick={() => <s>{item.x}</s>}>{item.label}</b>
              {item.extra && <em>{item.extra}</em>}
            </Show>
          </li>
        )}
      </For>
    </ul>
  );
}
// A hoisted root's setup: the consequent waits for the end of the list with the other roots.
export function Hoisted() {
  const view = (
    <section>
      <Show when={store.a === 1} fallback={store.b ? <u /> : <q />}>
        <>{store.c}</>
        <Show when={store.d}>deep {store.e}</Show>
      </Show>
    </section>
  );
  const later = <p>{store.f && <mark />}</p>;
  return [view, later];
}
// In a component's sole child, and in a fragment between expressions.
export const Wrapped = () => (
  <Card>
    <Show when={!store.g}>
      <header>{store.h}</header>
    </Show>
  </Card>
);
export const Between = () => (
  <>
    {store.i}
    <Show when={store.j}>{store.k}</Show>
    {store.l}
  </>
);
