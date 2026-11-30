// A `<Show>` body whose value is a root as written: lowered where the splicer puts the value
// (legacy lowered `<b />` after the fallback).
import { Show } from "solid-js";

<Show when={e} fallback={<li />}>
  {<b />}
</Show>;
