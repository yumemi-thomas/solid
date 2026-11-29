import { Show } from "solid-js";
import { store } from "./s";

export const a = <Show when={store.a} fallback="no">{store.b}</Show>;
