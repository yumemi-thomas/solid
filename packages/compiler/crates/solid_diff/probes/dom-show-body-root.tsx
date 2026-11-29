// A `<Show>` body whose value is a root as written: legacy lowers `<b />` after the fallback.
// Refused (a root whose value is a root as written).
import { Show } from "solid-js";

<Show when={e} fallback={<li />}>
  {<b />}
</Show>;
