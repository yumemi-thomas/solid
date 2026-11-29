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
