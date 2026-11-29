// The root's one effect (inventory §3): one slot, several, across nested elements, a called
// function's own function as the getter, handlers and objects as values.
import { store } from "./s";

const n = 2;
export const one = <view title={store.title} />;
export const two = <view a={store.a} b={store.b} />;
export const nested = (
  <view a={store.a}>
    <row b={store.b}>
      <cell c={store.c} />
    </row>
  </view>
);
export const called = <view title={(() => store.title)()} />;
export const calledMany = <view a={(() => store.a)()} b={store.b} />;
export const handler = <view onPress={store.handler} />;
export const calledHandler = <view onPress={(() => store.handler)()} />;
export const object = <view style={{ color: store.color, width: n }} />;
export const marked = <view title={/*@static*/ store.title} />;
export const withHoles = (
  <view title={store.title}>
    {store.a}
    <text>{store.b}</text>
  </view>
);
export const spreadProp = <view {...store.props} prop:value={(() => store.v)()} />;
export const spreadProps = <view prop:a={store.a} {...store.props} prop:b={store.b} c={store.c} />;
