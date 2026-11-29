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
