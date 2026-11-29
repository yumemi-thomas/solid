// Nested objects whose values Babel folds in place: kept whole, split into a style property,
// left in a style object with a spread, and deeper.
declare const rest: any, x: any;
const W = 1;
export const kept = <video something={{ value: { value: W + 1, x } }} />;
export const split = <div style={{ a: { b: W + 1 }, c: x }} />;
export const spread = <div style={{ ...rest, a: { b: `${W}px` } }} />;
export const deep = <div title={{ a: { b: { c: W * 2 }, d: "e" } }} />;
