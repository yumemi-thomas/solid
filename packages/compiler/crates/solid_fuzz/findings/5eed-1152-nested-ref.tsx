// solid-fuzz seed 0x5eed, iteration 1152 (shrunk): a nested one-part SSR template's ref temp is
// assigned before its name; legacy dropped it. An intended difference: docs/simplification.md step 9.
export function C(){<h1 e={v}>{}<summary a="">{n&<g ref={l}onC={()=>t()}></g>}<my-element k={[]}x={0}></my-element></summary></h1>}t=()=><>{}</>;t?<Switch k={<b></b>}><Match n={n()}>{}</Match><Match n={p}></Match></Switch>:<h e={{c:t()+1,"":""}}s={{}}/>
