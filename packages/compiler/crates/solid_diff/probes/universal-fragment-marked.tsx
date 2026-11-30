// solid-fuzz finding (seed 0x13): a condition branch's fragment of several children lowers to an
// array whose elements legacy classifies with no marker, so a marked child left raw counts as
// written; a fragment of one child is that child, marker read.
import { store } from "./s";
export const several = <view>{store.p && <>{/*@static*/ store.a}2</>}</view>;
export const one = <view>{store.p && <>{/*@static*/ store.a}</>}</view>;
export const both = <view>{store.p ? <>{/*@static*/ store.a}{/*@static*/ store.b}</> : null}</view>;
export const tags = <view>{store.p ? <>{/*@static*/ store.q && <i />}x</> : <>a{"b"}</>}</view>;
export const unmarked = <view>{store.p && <>{store.a}2</>}</view>;
