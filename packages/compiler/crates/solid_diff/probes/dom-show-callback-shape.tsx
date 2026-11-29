import { createSignal, createStore, Show } from "solid-js";
const [user] = createSignal<any>();
const [state] = createStore({ user: 1 }); export const a = <p><Show when={state.user}>{(u) => <b>{u()}</b>}</Show></p>;
