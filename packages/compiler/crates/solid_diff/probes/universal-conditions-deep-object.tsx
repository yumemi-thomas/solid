// A fragment under an object in a condition branch: a value of its own, so the test is memoized
// (universal-condition-branch-fragment-value.tsx).
import { store } from "./s";
export const object = <view>{store.a ? { v: <>x</> } : null}</view>;
