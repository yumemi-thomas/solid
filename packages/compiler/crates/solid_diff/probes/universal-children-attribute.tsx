// The `children` attribute on native elements (inventory §3).
import { store } from "./s";

export const text = <view children="text" />;
export const expression = <view children={store.a} />;
export const folded = <view children={"x"} />;
export const withJsx = <view children={store.a}>jsx</view>;
export const last = <view children="a" children={store.b} />;
export const reset = <view children={store.a} textContent="t" />;
export const voidElement = <img children={store.a} />;
export const withSpread = <view {...store.props} children={store.a} />;
export const jsx = <view children={<b>{store.b}</b>} />;
export const condition = <view children={store.ok ? <i /> : null} a={<u />} />;
export const entities = <view children="a &amp; b" />;
export const whitespace = <view children={store.c}>{" "}</view>;
export const newline = <view children={store.c}>
</view>;
export const beforeSpread = <view children="a" {...store.p} />;
export const beforeSpreadExpression = <view children={x} {...store.p} />;
export const beforeSpreadDynamic = <view children={store.c} {...store.p} />;
export const beforeSpreadWithJsx = <view children={x} {...store.p}>jsx</view>;
