// solid-fuzz seed 0x5eed, iteration 907 (shrunk): a later declarator's temps; legacy declared them
// inside the earlier declarator's `this` capture arrow. An intended difference: docs/simplification.md step 16.
let d=<p>{this}</p>,f=<b>{s}</b>
