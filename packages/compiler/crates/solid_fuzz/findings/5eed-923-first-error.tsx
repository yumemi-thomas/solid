// solid-fuzz seed 0x5eed, iteration 923 (shrunk): a removed `classList` and a <span> in a
// universal <view> in one declaration, in dynamic mode; legacy reported the last error, the
// rebuild the first. An intended difference: docs/simplification.md step 5.
export const a=<div classList={{}}/>,b=<view><span/></view>
