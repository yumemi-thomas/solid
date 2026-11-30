// solid-fuzz seed 0x5eed, iteration 1577 (shrunk): a later declarator's temps; legacy declared them
// inside the TypeScript-wrapped declarator's arrow. An intended difference: docs/simplification.md step 16.
export const a = <view>{store.a}</view> as any, b = <text>{store.b}</text>;
