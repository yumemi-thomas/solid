// solid-fuzz seed 0x5eed, iteration 1537 (shrunk): `(b < c) > c`; legacy printed `b < c > c`, which
// reads as type arguments. An intended difference: docs/simplification-batch-3.md step 2.
export const four = (b < c) > c;
