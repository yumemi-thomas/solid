// solid-fuzz seed 0x5eed, iteration 1704 (shrunk): a hole before a value folded through a binding;
// legacy inserted the value as a hole, the rebuild writes it as template text. An intended
// difference: docs/simplification-batch-3.md step 3.
const label = "l";
export const a = <details>{f()}{label}</details>;
