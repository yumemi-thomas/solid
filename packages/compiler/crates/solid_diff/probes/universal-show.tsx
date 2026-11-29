// `<Show>` holes in native elements (inventory §3, §7): the ternary lowered before its condition
// is decided, its consequent a root lowered inline.
import { Show } from "solid-js";
import { store } from "./s";

export const text = <view><Show when={store.ok}>loading</Show></view>;
export const element = <view><Show when={store.ok}><b>{store.b}</b></Show></view>;
export const several = <view><Show when={store.ok}>a<b />{store.c}</Show><text>{store.t}</text></view>;
export const fallback = <view><Show when={store.ok} fallback={<i>wait</i>}>x</Show></view>;
export const fallbackText = <view><Show when={store.ok} fallback="wait">{store.x}</Show></view>;
export const fallbackCondition = (
  <view><Show when={store.ok} fallback={store.no ? <a /> : <b />}>x</Show></view>
);
export const fallbackFragment = <view><Show when={store.ok} fallback={<>a{store.f}</>}>x</Show></view>;
export const callback = <view><Show when={store.user()}>{(user) => <b>{user().name}</b>}</Show></view>;
export const empty = <view><Show when={store.ok} /></view>;
export const staticWhen = <view><Show when={true}><b /></Show></view>;
export const inlineInside = <view><Show when={store.ok}><b a={<i />} ref={store.r}>{<u />}</b></Show></view>;
export const deferredInside = <view><Show when={store.ok}><b a={store.a && <i />} /></Show></view>;
export const inComponent = <Comp><Show when={store.ok}><view a={<i />} /></Show></Comp>;
export const nested = (
  <view>
    <Show when={store.a}>
      <Show when={store.b}>{store.c}</Show>
    </Show>
  </view>
);
