// solid-fuzz seed 0x5eed, iteration 719 (shrunk): `a < b > c` keeps the parentheses of its left
// operand; legacy dropped them. An intended difference: simplification-batch-3.md step 2.
interface e	extends t<n>{}export interface s extends r{}s<M>{}/function(){(<u/>)}
