// A fragment under an object in a condition branch: refused, its lowered value is not described
// there.
import { store } from "./s";
export const object = <view>{store.a ? { v: <>x</> } : null}</view>;
