// solid-fuzz seed 0x5eed, iteration 67 (shrunk): a return root's temps; legacy declared them in
// the attribute arrow its walk entered first. An intended difference: docs/simplification.md step 16.
export function r(){return<C a={<div e={()=>{f}}>{x}</div>}/>}
