// solid-fuzz seed 0x5eed, iteration 1299 (shrunk): an SSR `children` object is written as it is;
// legacy folded its values. An intended difference: simplification-batch-4.md.
export const p=<v children={{a:{b:{c:W*2}}}}/>
const W=1
