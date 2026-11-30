// A root nested in the attribute of a declaration's root is laid out (and checked) before the next
// statement's roots: source order (legacy lowered it at the end of the statement list).
declare const f: () => void, x: boolean;
export const outer = <div title={x ? <b bool:hidden={x} /> : "none"}>{x}</div>;
export const next = <p oncapture:click={f} />;
