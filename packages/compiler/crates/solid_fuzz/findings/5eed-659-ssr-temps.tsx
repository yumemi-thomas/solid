// solid-fuzz seed 0x5eed, iteration 659 (shrunk): a statement root's temps; legacy declared them in
// a later declarator's function. An intended difference: docs/simplification.md step 16.
export function e(){const a=<div>{x}</div>,b=<C a={y()}/>}
