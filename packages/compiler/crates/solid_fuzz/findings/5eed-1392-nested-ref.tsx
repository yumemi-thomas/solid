// solid-fuzz seed 0x5eed, iteration 1392 (shrunk): a nested one-part SSR template's ref temp is
// assigned before its name; legacy dropped it. An intended difference: docs/simplification.md step 9.
v=<For h={t}>{()=><li t=""e={x&<div ref={(e)()}></div>}>{(()=>{})()}</li>}</For>
