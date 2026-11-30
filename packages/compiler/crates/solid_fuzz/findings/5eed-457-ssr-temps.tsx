// solid-fuzz seed 0x5eed, iteration 457 (shrunk): an SSR statement root's temps go before its
// statement; legacy declared them later. An intended difference: docs/simplification.md step 16.
let d=<p>{a}</p>,f=<b>{this}</b>
