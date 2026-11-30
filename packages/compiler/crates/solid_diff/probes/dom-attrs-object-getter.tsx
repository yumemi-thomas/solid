// An accessor in an object attribute: the object is not split, and the runtime reads it as
// written (`_$style(_el$, _v$, _$p)`, `_$ssrStyle(...)`), as it reads any `style={obj}`. Legacy
// split it, setting `color` to the getter's function (DOM) or dropping it (SSR).
import { createSignal } from "solid-js";
export const [c, setC] = createSignal("red");
export const a = <div style={{ get color() { return c(); } }} />;
