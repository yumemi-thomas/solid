// solid-fuzz seed 0x5eed, iteration 433 (shrunk): the rebuild reports the first compile error;
// legacy the last. An intended difference: docs/simplification.md step 5.
export const a=<div classList={{}}/>,b=<view><span/></view>
