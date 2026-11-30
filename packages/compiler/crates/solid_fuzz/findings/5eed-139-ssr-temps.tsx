// solid-fuzz seed 0x5eed, iteration 139 (shrunk): an SSR statement root's temps go before its
// statement; legacy declared them later. An intended difference: docs/simplification.md step 16.
export function r(){const a=<div>{s}</div>,b=()=>{;}}
