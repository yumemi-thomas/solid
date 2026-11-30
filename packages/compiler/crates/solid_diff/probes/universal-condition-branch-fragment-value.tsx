// A fragment in a condition branch where the branch does more than pass its value on (an object,
// a template literal, a member) is a value of its own, as reactive as an element's call: the
// test is memoized, as in DOM output and in Babel's universal output (batch 5).
import { store } from "./s";
export const object = <view>{store.a ? { v: <>x</> } : null}</view>;
export const template = <view>{store.a ? `t${<>x</>}` : "none"}</view>;
export const member = <view>{store.a ? (<>xy</>).length : 0}</view>;
export const nested = <view>{store.a ? [{ v: <>x</> }, <>y</>] : null}</view>;
