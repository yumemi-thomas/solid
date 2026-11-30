// solid-fuzz seed 0x5eed, iteration 1709 (shrunk): a nested one-part SSR template keeps its temps;
// legacy dropped them. An intended difference: docs/simplification.md step 9.
export const a=<main>{n?<select value={()=>(<b/>)}/>:""}</main>
