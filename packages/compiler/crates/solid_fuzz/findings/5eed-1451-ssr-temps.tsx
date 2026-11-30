// solid-fuzz seed 0x5eed, iteration 1451 (shrunk): an SSR statement root's temps are declared
// before its statement. An intended difference: docs/simplification.md step 16.
export function r(){const a=<div>{x}</div>,b=()=>{o}}
