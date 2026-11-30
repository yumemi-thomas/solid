// solid-fuzz seed 0x5eed, iteration 421 (shrunk): an SSR statement root's temps go before its
// statement; legacy declared them later. An intended difference: docs/simplification.md step 16.
let d=<p><style></style>{a}</p>,f=<b>{this}</b>
