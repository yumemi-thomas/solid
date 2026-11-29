import { createSignal, createStore, Show } from "solid-js";
const [user] = createSignal<any>();
declare let w: any; export const a = <p><Show when={w}>{(u) => <b>{u().length}</b>}</Show></p>;
