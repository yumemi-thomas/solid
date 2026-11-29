// solid-fuzz finding (seed 0x4, iteration 2114): every DOM and SSR task.
// A root whose `this` capture wraps its value: legacy's deferred walk enters the capture's arrow
// as a function its transform walk processes, so the lowered `<Show>` body (a fragment whose
// value is the raw `n ? <b /> : 1`) lowers, then the fallback, then `<b />`. And a `<Show>`
// body whose value is a root as written (`{<b />}`) lowers in a later pass, after the
// fallback: refused.
import { Show } from "solid-js";

export const a = (
  <Show when={e} fallback={<li title={this.e} />}>
    {n ? <b /> : 1}
  </Show>
);
