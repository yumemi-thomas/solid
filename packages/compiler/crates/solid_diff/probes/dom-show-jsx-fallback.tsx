import { Show } from "solid-js";
import { store } from "./s";

// A JSX element written as the fallback attribute's value.
export const A = () => <Show when={store.user} fallback=<i>none</i>>{store.name}</Show>;
