// solid-fuzz findings (seeds 0xa, 0xb): a `<Show>` lowered to its wrapper fragment in a function
// hole: legacy escapes the fragment (its one child is the ternary, not an element).
import { Show } from "solid-js";
export const a = <span>{() => (p ? <Show when={q} fallback={<b />}><b /></Show> : <b />)}</span>;
