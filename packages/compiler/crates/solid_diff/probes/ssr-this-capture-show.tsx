// solid-fuzz finding (seed 0xc, iteration 48308): a module-level root wrapped in the `this`
// capture, holding a lowered `<Show>`: legacy lowers the body before the fallback. Refused.
import { Show } from "solid-js";
const v = (
  <h1>
    <Show when={w} fallback={<a e={this.e} />}>
      {m > <b />}
    </Show>
  </h1>
);
