// solid-fuzz seed 0x5eed, iteration 607 (shrunk): a value folded through a binding is template text, not a hole.
// An intended difference: docs/simplification-batch-3.md step 3.
const n=2
export function r(){}export const n=<p>{s()}{n}</p>
