// Dynamic mode: DOM elements a universal element lowers in the middle of its own layout
// (static attribute values, refs, holes, spread children) and by the deferred walk (dynamic
// attribute values), and in its component and fragment children (inventory §8).
import { store } from "./s";

export const attributes = (
  <view static={<div class="s" />} dynamic={<span>{store.a}</span>} last={store.b} />
);
export const holes = (
  <view>
    {<div onClick={() => store.go()} />}
    {store.on ? <span /> : <b>{store.c}</b>}
    {...[<i />]}
  </view>
);
export const viaComponent = (
  <view>
    <Comp>
      <div>{store.d}</div>
      <mesh />
    </Comp>
  </view>
);
export const viaFragment = (
  <view>
    <>
      <p />
      <group />
    </>
  </view>
);
