// A TypeScript-wrapped JSX declarator beside a bare one (inventory §1 item 3).
import { store } from "./s";

export const a = <view>{store.a}</view> as any,
  b = <text>{store.b}</text>;
export const c = (<view /> as unknown) as object,
  d = 1;
export const e = <view>{store.e}</view> as any,
  f = <view />,
  g = <text>{store.g}</text>;
export function inner() {
  const h = <view a={store.ok && <b />}>{store.h}</view> satisfies object,
    i = <text>{store.i}</text>,
    j = (<view>{<u>{store.j}</u>}</view>)!;
  return [h, i, j];
}
export const k = 1,
  l = <view /> as any,
  m = <>{store.m}</>;
