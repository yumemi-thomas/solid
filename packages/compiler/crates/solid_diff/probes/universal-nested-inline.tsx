// Nested roots legacy's universal transform lowers while it lowers their parent (inventory §1,
// §2.2): static attribute values, refs, holes and spread children, before the parent's later
// names; and the deferred ones inside them.
import { store } from "./s";

export const attrs = <view a={<b />} c={<i d={<u />} />} e={store.e} />;
export const deferredInside = <view a={<b c={store.c && <i />} />}>{store.x}</view>;
export const handlers = <view onPress={() => <b />} make={function () { return <i>{store.i}</i>; }} />;
export const refs = <view ref={(el) => el.add(<b />)} ref={store.r} />;
export const spreadOrder = <view a={<b ref={store.r} />} ref={store.s} {...store.p} c={<i />} />;
export const holes = (
  <view>
    {[<a />, <b />]}
    {store.ok ? <c>{store.c}</c> : <d />}
    {<e>{store.e}</e>}
    {<f a={store.f} />}
    {<Comp ref={store.ref()} />}
    {<><g>{store.g}</g></>}
    {store.list.map((item) => <row>{item}</row>)}
    <text>{store.t}</text>
  </view>
);
export const spreadChildren = <view>{...[<a />]}{...store.items.map(() => <b />)}</view>;
export const inComponent = (
  <Comp>
    <view a={<b />}>{<c>{store.c}</c>}</view>
  </Comp>
);
export const inFragment = <><view a={<b />} /><view>{<c />}</view></>;
export const hoisted = () => {
  const v = <view a={<b />}>{store.ok && <c />}</view>;
  return <view>{v}{<d>{store.d}</d>}</view>;
};
export const wrapped = <view title={this.x}>{<i>{store.y}</i>}</view>;
