import { createSignal, createStore, Show } from "solid-js";
const [user] = createSignal<any>();
export const a = <p><Show when={/*@static*/ user()}>{(u) => <b>{u().name}</b>}</Show></p>;
