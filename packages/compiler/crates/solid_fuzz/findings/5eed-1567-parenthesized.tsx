// solid-fuzz seed 0x5eed, iteration 1567 (shrunk): `a < b > c` keeps the parentheses of its left
// operand; legacy dropped them. An intended difference: simplification-batch-3.md step 2.
function n(){<p>{(b<c)>c}</p>}
