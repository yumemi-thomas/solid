// The universal options' code paths: effect and memo wrappers, conditions, the static marker,
// built-ins (inventory §5).
import { For, Show } from "solid-js";
import { store } from "./s";

export const effect = <view title={store.title} />;
export const effects = <view a={store.a} b={store.b} />;
export const condition = <view>{store.ok ? store.a : store.b}</view>;
export const marked = <view title={/*@once*/ store.title}>{/*@once*/ store.x}</view>;
export const builtIn = <For each={store.items}>{(item) => <text>{item}</text>}</For>;
export const show = (
  <view>
    <Show when={store.ok}>yes</Show>
  </view>
);
export const component = <Comp a={store.ok ? store.a : store.b}>{store.c}</Comp>;
