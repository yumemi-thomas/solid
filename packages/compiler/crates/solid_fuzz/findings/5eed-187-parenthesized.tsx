// solid-fuzz seed 0x5eed, iteration 187 (shrunk): legacy dropped the parentheses of a comparison operand.
// An intended difference: docs/simplification-batch-3.md step 2.
({n:()=>s<r><textarea>{}<li><b/></li></textarea>>(n()+'').h(()=>{})})
