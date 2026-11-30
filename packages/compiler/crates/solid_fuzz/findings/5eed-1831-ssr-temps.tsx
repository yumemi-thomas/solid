// solid-fuzz seed 0x5eed, iteration 1831 (shrunk): an earlier declarator's setup goes before the
// statement. An intended difference: docs/simplification.md step 16.
let d=<p>{a}</p>,f=<b>{this}</b>