// A TypeScript-wrapped JSX declarator beside a bare one (inventory §1 item 3).
import { store } from "./s";

export const a = <view>{store.a}</view> as any,
  b = <text>{store.b}</text>;
export const c = (<view /> as unknown) as object,
  d = 1;
