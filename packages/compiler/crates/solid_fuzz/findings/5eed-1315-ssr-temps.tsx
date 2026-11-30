// solid-fuzz seed 0x5eed, iteration 1315 (shrunk): an SSR statement root's temps are declared before its statement.
// An intended difference: docs/simplification.md step 16.
let d=<p>{a}</p>,f=<b>{this}</b>
