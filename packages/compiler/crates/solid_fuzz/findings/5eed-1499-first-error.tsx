// solid-fuzz seed 0x5eed, iteration 1499 (shrunk): several compile errors; the rebuild reports the
// first, legacy the last. An intended difference: docs/simplification.md step 5.
export const a=<div classList={{}}/>,b=<view><span/></view>
