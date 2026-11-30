// solid-fuzz seed 0x5eed, iteration 1338 (shrunk): a nested one-part SSR template's ref temp is
// assigned before its name; legacy dropped it. An intended difference: docs/simplification.md step 9.
(()=><For h={p}>{()=><li>{<g onC={()=>t()}ref={l}></g>}{/ /}</li>}</For>)
