// solid-fuzz finding (seed 0x10): a static marker before a callback's body keeps the `<Show>`
// component (legacy lowered it, and the marker landed on the ternary's consequent).
import { createSignal } from "solid-js";
const [user] = createSignal<any>();
export const a = <Card><Show when={user()}>{(u) => /*@static*/ <b>{}</b>}</Show></Card>;
