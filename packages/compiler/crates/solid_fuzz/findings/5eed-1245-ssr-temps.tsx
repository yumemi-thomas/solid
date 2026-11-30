// solid-fuzz seed 0x5eed, iteration 1245 (shrunk): a later declarator's `this` capture; legacy
// declared the earlier declarator's temps in its arrow. An intended difference: docs/simplification.md step 16.
let d=<p><a o={v}>{}</a>{a}</p>,f=<b>{this}</b>
