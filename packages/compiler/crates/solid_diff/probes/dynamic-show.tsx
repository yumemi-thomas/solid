// Dynamic mode: lowered <Show> in a universal hole and in a DOM hole.
import { Show } from "solid-js";
import { store } from "./s";

export const universal = (
  <view>
    <Show when={store.on} fallback={<mesh />}>
      <group />
      <div />
    </Show>
  </view>
);
export const dom = (
  <div>
    <Show when={store.on} fallback={<span />}>
      <mesh />
    </Show>
  </div>
);
