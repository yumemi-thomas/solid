import { Show } from "solid-js";
import { store } from "./s";

// A callback child whose `when` is not a plain read (an imported object's member may be a
// getter) keeps the component.
export const A = () => <Show when={store.user}>{(u) => <b>{u().name}</b>}</Show>;
