// solid-fuzz finding (seed 0x10): a static marker before a lowered callback's body marks the
// consequent legacy writes there, which keeps the ternary's test unmemoized (refused).
import { createSignal } from "solid-js";
const [user] = createSignal<any>();
export const a = <Card><Show when={user()}>{(u) => /*@static*/ <b>{}</b>}</Show></Card>;
