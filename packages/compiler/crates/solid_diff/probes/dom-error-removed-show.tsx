// A removed attribute in a `<Show>` callback child.
import { Show } from "solid-js";
export const A = (props: { x?: { name: string } }) => (
  <Show when={props.x}>
    {(value) => <p classList={{ on: !!value() }}>{value().name}</p>}
  </Show>
);
