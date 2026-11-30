// A component's fragment child whose one child is a static zero-argument arrow call written in
// the source is returned as written: only the ref setup the transform builds is split out of
// its arrow. Legacy split the written call into the getter's statements.
export const a = <C><>{/*@static*/ (() => { const v = 1; return v; })()}</></C>;
export const b = <C><><>{/*@static*/ (() => 2)()}</></></C>;
declare function C(props: { children: any }): any;
