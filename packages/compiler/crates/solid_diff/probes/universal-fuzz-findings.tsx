// Fuzz findings on universal output.
import { store } from "./s";

// A condition whose test holds an element: legacy decides the memo on the lowered test, where
// the element is a call.
export const test = <view>{store.x & <b /> ? <c /> : store.d}</view>;
export const and = <view>{(store.x | <b />) && <c />}</view>;
export const staticTest = <view>{`` & <b /> ? <c /> : n(<d />)}</view>;
// A component lowered inline (in a static attribute) keeps its props raw; the transform walk of
// the getter around it later goes through its output before the sibling's getter.
export const order = (
  <Errored>
    <a a={`` ? <O r={<b />} s={<i />} /> : store.d} />
    <p.g r={<u>r</u>} />
  </Errored>
);
// A static marker before a branch's element stays on its lowered call: the branch is static.
export const marked = <view>{store.a && /*@static*/ <b>{store.b}</b>}</view>;
