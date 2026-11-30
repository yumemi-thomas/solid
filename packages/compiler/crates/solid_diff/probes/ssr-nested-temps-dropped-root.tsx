// solid-fuzz finding (seed 0xbeef, iteration 81654): a nested select of one template part whose
// value holds a root: legacy dropped the template's temps unlowered (no template for `<b />`); the
// rebuild assigns them before the name, the root in the value lowered.
declare function fn(node: any): any;
declare const on: boolean;
export const a = <main>{on ? <select value={() => fn(<b />)} /> : "q"}</main>;
