// A root nested in the attribute of a declaration's root is lowered (and checked) at the end of
// the statement list, after the next statement's roots.
declare const f: () => void, x: boolean;
export const outer = <div title={x ? <b bool:hidden={x} /> : "none"}>{x}</div>;
export const next = <p oncapture:click={f} />;
