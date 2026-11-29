// Text nodes and hole anchors (inventory §3, §10 item 6).
import { store } from "./s";

const name = "John";
export const one = <text>Hello</text>;
export const entities = <text>a &amp; b &lt;c&gt;</text>;
export const merged = <text>Hi {"<x>"} {name}</text>;
export const hole = <text>Hello {store.name}</text>;
export const holes = <text>{store.a}{store.b} and {store.c}</text>;
export const together = (
  <text>
    {store.a} {store.b}
  </text>
);
export const spaces = <view> <text /> </view>;
export const lines = (
  <view>
    <text />
    <text>x</text>
  </view>
);
export const nested = (
  <view>
    <row>
      <cell>{store.a}</cell>
    </row>
    tail
  </view>
);
export const called = <text>{store.read()}</text>;
export const conditional = <text>{store.ok ? store.a : store.b}</text>;
export const logical = <text>{store.ok && store.a}</text>;
export const spreadChild = <view>{...store.items}</view>;
export const fragmentChild = (
  <view>
    <>
      <text>a</text>
      {store.b}
    </>
  </view>
);
