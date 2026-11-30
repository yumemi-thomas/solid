// solid-fuzz finding (seed 0xbeef, iteration 81654): a nested select of one template part whose
// value holds a root: its temps are assigned before the template's name, the root in the value
// lowered (simplification step 9; legacy dropped them, never lowering `<b />`).
declare function fn(node: any): any;
declare const on: boolean;
export const a = <main>{on ? <select value={() => fn(<b />)} /> : "q"}</main>;
