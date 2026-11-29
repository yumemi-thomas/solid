import { createSignal, createStore, Show } from "solid-js";
const [user] = createSignal<any>();
const W = "w"; export const a = <p><Show when={W}>{(u) => <b>{u().length}</b>}</Show></p>;
