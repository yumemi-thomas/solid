// Fragments deeper inside a condition branch, classified as lowered: their values, the elements
// beside them (calls), and the branch's own reads.
import { store } from "./s";
export const dynamicChild = <view>{store.a ? (store.b ? <>{store.c}</> : null) : null}</view>;
export const element = <view>{store.a ? (store.b ? <>x</> : <text />) : null}</view>;
export const logical = <view>{store.a ? store.b && <>x</> : null}</view>;
export const logicalRead = <view>{store.a ? store.b() || <>x</> : null}</view>;
export const array = <view>{store.a ? [<>x</>, <>{store.d}</>] : null}</view>;
export const several = <view>{store.a ? (store.b ? <>x{"y"}</> : <>z</>) : <>w</>}</view>;
export const nestedFragment = <view>{store.a ? [<><>x</></>] : null}</view>;
export const withElement = <view>{store.a ? [<><text /></>] : null}</view>;
export const markedBranch = <view>{store.a ? /*@static*/ (store.b ? <>x</> : null) : null}</view>;
export const logicalTest = <view>{store.a && (store.b ? <>x</> : null)}</view>;
// A nested fragment's value is read with no marker, its one child's included; the branch's own
// fragment reads it.
declare const ok: boolean;
export const marked = <view>{store.a ? (ok ? <>{/*@static*/ store.c}</> : null) : null}</view>;
export const markedSeveral = <view>{store.a ? (ok ? <>{/*@static*/ store.c}x</> : null) : null}</view>;
export const markedArray = <view>{store.a ? [<>{/*@static*/ store.c}</>] : null}</view>;
export const markedNested = <view>{store.a ? [<><>{/*@static*/ store.c}</></>] : null}</view>;
export const markedOwn = <view>{store.a ? <><>{/*@static*/ store.c}</></> : null}</view>;
export const markedOwnSeveral = <view>{store.a ? <><>{/*@static*/ store.c}</>x</> : null}</view>;
