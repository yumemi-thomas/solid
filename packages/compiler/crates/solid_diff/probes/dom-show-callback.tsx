import { Show } from "solid-js";
import { store } from "./s";

// A callback child lowers to its body with `u()` read as `when`: not modelled yet.
export const A = () => <Show when={store.user}>{(u) => <b>{u().name}</b>}</Show>;
