// Nested roots lowered inline and deferred, at every site (inventory §1, §2.2).
import { store } from "./s";

export const attrs = (
  <view static={<span />} dynamic={store.ok ? <b /> : null} handler={() => <i />} />
);
export const hole = <view>{store.ok ? <a /> : <b />}</view>;
export const holeStatic = <view>{[<a />, <b />]}</view>;
export const spreadChild = <view>{...[<a />]}</view>;
export const ref = <view ref={(el) => <a el={el} />} />;
export const afterSibling = (
  <view>
    <text>{store.a}</text>
    {store.ok && <b />}
  </view>
);
export const component = <Comp render={<view />}>{<text />}</Comp>;
export const fragment = <>{store.ok ? <a /> : null}</>;
export const statement = () => {
  const inner = <view>{store.ok ? <a>{store.x}</a> : null}</view>;
  return inner;
};
