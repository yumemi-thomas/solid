// solid-fuzz finding (seed 0xbeef, iteration 81654): a nested select of one template part whose
// value holds a root: legacy drops the template's temps unlowered, so the root in the value is
// never lowered (no template for `<b />`). Refused.
declare function fn(node: any): any;
declare const on: boolean;
export const a = <main>{on ? <select value={() => fn(<b />)} /> : "q"}</main>;
