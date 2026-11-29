// Spreads on native elements (inventory §3, §10 item 4).
import { store } from "./s";

export const one = <view {...store.props} />;
export const before = <view a="1" b={store.b} {...store.props} />;
export const after = <view {...store.props} a="1" b={store.b} c={store.ok ? store.x : store.y} />;
export const two = <view {...store.a} {...store.b()} />;
export const refs = <view ref={store.el} {...store.props} prop:x={store.x} />;
export const children = <view {...store.props}> </view>;
export const empty = <view {...store.props}></view>;
export const keyed = <view {...store.props} $key="k" children={store.c} />;
