// solid-fuzz seed 0x5eed, iteration 281 (shrunk): an SSR statement root's temps go before its
// statement; legacy declared them later. An intended difference: docs/simplification.md step 16.
function r(){const a=<div><O n={n}/></div>,b=()=>{;}}
