// Conditional holes: which tests are memoized, hoisted or inline, and the shapes they keep.
declare const a: () => boolean, b: () => string, c: boolean, n: () => number, x: { y: number };
export const ternary = <p>{a() ? b() : "no"}</p>;
export const staticTest = <p>{c ? b() : "no"}</p>;
export const staticBranches = <p>{a() ? "yes" : "no"}</p>;
export const booleanTest = <p>{n() > 1 ? b() : null}</p>;
export const negatedTest = <p>{!a() ? b() : null}</p>;
export const nested = <p>{a() ? (n() > 2 ? b() : "small") : x.y ? b() : "none"}</p>;
export const and = <p>{a() && b()}</p>;
export const andBoolean = <p>{n() === 1 && b()}</p>;
export const andStaticLeft = <p>{c && b()}</p>;
export const andStaticRight = <p>{a() && "yes"}</p>;
export const or = <p>{a() || b()}</p>;
export const orChain = <p>{(a() && b()) || "fallback"}</p>;
export const coalesceChain = <p>{(a() && b()) ?? "fallback" ?? "more"}</p>;
export const andInTernary = <p>{a() ? n() > 1 && b() : b()}</p>;
export const twoConditions = <p>{a() ? b() : "x"}{c && b()}</p>;
export const memberTest = <p>{x.y ? b() : "z"}</p>;
export const markedBranch = <p>{a() ? /*@static*/ b() : "no"}</p>;
