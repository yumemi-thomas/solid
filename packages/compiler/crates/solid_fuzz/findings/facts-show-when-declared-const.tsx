// Found while adding error-parity probes, not by the fuzzer: `solid-diff --facts --filter
// <this file>` (with it copied into solid_diff's probes) reports 3 static values unanswered
// (dom, dom-hydratable, dom/static-marker): legacy asks for the static value of `x`, an ambient
// `declare const` without an initializer, in `<Show when={x}>`, and gets `Flag(None)`; the
// rebuild's static-values fact has no answer. The output is the same on both sides.
import { Show } from "solid-js";
declare const x: boolean;
export const a = (
  <Show when={x} fallback={<span>fine</span>}>
    <div>cell</div>
  </Show>
);
