// Nested roots legacy's universal transform leaves raw for its deferred walk (inventory §1):
// dynamic attribute values, spread sources and props, component props and children, fragment
// expression children.
import { For } from "solid-js";
import { store } from "./s";

export const effect = <view content={store.ok ? <text>a</text> : <text>b</text>} />;
export const effects = <view a={store.ok ? <a /> : null} b={store.b} />;
export const spreadProps = <view {...store.props} render={<text />} dynamic={store.ok && <b />} />;
export const spreadSource = <view {...(store.ok ? { child: <i /> } : {})} />;
export const componentProps = <Comp fallback={<text>wait</text>} render={() => <view />} />;
export const componentChildren = (
  <view>
    <Comp>{store.ok ? <text>{store.a}</text> : null}</Comp>
  </view>
);
export const callback = <For each={store.items}>{(item) => <row title={item.title}>{item.name}</row>}</For>;
export const fragment = <>{store.ok ? <a /> : null}{<b />}</>;
export const statement = () => {
  const inner = <Comp render={<view a={store.a} />} />;
  return <view>{inner}</view>;
};
export class Fields {
  list = <For each={store.items}>{(item) => <row>{item}</row>}</For>;
}
export const chain = <view a={store.ok ? <b c={store.c ? <i d={store.d && <u />} /> : null} /> : null} />;
export const slots = <view a={store.ok && <b />} b={store.no || <i />} c={store.c} />;
export const called = <view a={(() => <b />)()} />;
export const hoisted = function () {
  const v = <view a={store.ok && <b />}>{store.x}</view>;
  return v;
};
export const componentInNative = (
  <view>
    <Comp render={<i />} when={store.ok && <b />} />
    <text>{store.a}</text>
  </view>
);
export const fragmentInNative = <view><>{store.ok && <a />}</></view>;
export const nativeInComponent = (
  <Comp>
    <view a={store.ok && <i />} />
    {store.ok ? <b /> : null}
  </Comp>
);
export const getters = <view {...store.p} a={store.ok ? <a /> : <b />} b={<c />} />;
export const inFunction = <view a={store.ok && (() => <b c={store.c && <i />} />)} />;
