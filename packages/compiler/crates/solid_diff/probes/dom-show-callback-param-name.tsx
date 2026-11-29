// solid-fuzz finding (seed 0x3, iteration 97919): a lowered `<Show>` callback whose parameter is
// named `_el$`: legacy collects its taken names after lowering, so the name is free.
import { createSignal, Show } from "solid-js";
const [user] = createSignal<{ s: [] }>();
export const t = (
  <div>
    <Show when={user()}>{(_el$) => <><b>{}</b></>}</Show>
  </div>
);
