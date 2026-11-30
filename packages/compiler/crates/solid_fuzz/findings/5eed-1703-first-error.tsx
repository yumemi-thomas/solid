// solid-fuzz seed 0x5eed, iteration 1703 (shrunk): two failing declarators; legacy reported the
// last error. An intended difference: docs/simplification.md step 5.
export const a = <div />, c = <i classList={{ c: 1 }} /> as any, d = <b classList={{ d: 1 }} />;
