// solid-fuzz finding (seed 0x5eed): legacy's `detectExpressions` reads a `children` expression
// promoted to the element's child as an attribute too, so a folded one still names a walk.
const hello = "";
export const a = <section><e children={hello} /></section>;
export const b = <section><O /></section>;
