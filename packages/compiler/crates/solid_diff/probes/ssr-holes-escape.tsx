// How a hole's value is escaped: literals stay or escape, results of functions, conditionals,
// `&&`, template literals and arrows called in place escape in place, anything else is wrapped.
declare const a: any, b: any, c: any, s: () => string;
export const plain = <p>{a}</p>;
export const call = <p>{s()}</p>;
export const branches = <p>{a ? "<x>" : 'y & z'}</p>;
export const dynamicBranches = <p>{s() ? "<x>" : b}</p>;
export const and = <p>{a && "<b>"}</p>;
export const or = <p>{a || "<b>"}</p>;
export const coalesce = <p>{a ?? "<b>"}</p>;
export const template = <p>{`<${a}>`}</p>;
export const binary = <p>{a + "<" + b}</p>;
export const unary = <p>{-a} {!b} {typeof c}</p>;
export const number = <p>{1e21}</p>;
export const arrow = <p>{() => a}</p>;
export const block = <p>{() => { if (a) return "<a>"; return b; }}</p>;
export const fn = <p>{function () { return a; }}</p>;
export const iife = <p>{(() => "<i>")()}</p>;
export const iifeBlock = <p>{(function () { return b; })()}</p>;
export const marked = <p>{/*@static*/ s()}</p>;
export const spread = <p>{...a}</p>;
export const spreadDynamic = <p>{...s()}</p>;
export const several = <p>{a}{b} text {c}</p>;
export const raw = <script>{s()}</script>;
export const rawStyle = <style>{a}</style>;
export const foreign = <svg><style>{a}</style></svg>;
export const member = <p>{a.b}</p>;
