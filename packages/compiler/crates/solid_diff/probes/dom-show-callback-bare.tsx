import { createSignal, createStore, Show } from "solid-js";
const [user] = createSignal<any>();
export const a = <p><Show when={user()}>{(u) => <b onClick={u}>x</b>}</Show></p>;
