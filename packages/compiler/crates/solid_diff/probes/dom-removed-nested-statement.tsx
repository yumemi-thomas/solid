// A root nested in the attribute of a root in an expression is lowered (and checked) after its
// statement, before the next statement's roots.
declare const f: () => void, x: boolean, render: (node: unknown) => void;
render(<div title={x ? <b bool:hidden={x} /> : "none"}>{x}</div>);
export const next = <p oncapture:click={f} />;
