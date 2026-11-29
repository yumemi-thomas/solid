// Dynamic mode: universal helpers take a `2` suffix and print before the DOM's; the wrappers
// and built-ins come from the top module (inventory §8).
import { store } from "./s";

export const all = (
  <div onClick={() => store.go()} class={store.c} style={{ color: store.color }}>
    <For each={store.list}>
      {item => (
        <view {...store.props} ref={store.r} title={store.t}>
          text {item} more
          <Comp {...store.p} ref={store.cr} />
        </view>
      )}
    </For>
    <Show when={store.on}>
      <span />
    </Show>
  </div>
);
export const text = <view>a {store.x} b</view>;
