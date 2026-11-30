// solid-fuzz seed 0x5eed, iteration 311 (shrunk): a statement root's hydration key; legacy
// declared it in the attribute function its walk entered first. An intended difference:
// docs/simplification.md step 16.
export const f=<d n={()=>a}b={function(){r}}/>
