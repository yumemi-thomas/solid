// A parse error after non-ASCII text.
const s = "✓😀";
export const a = <div>{s}</div>;
export const b = <div>{</div>;
