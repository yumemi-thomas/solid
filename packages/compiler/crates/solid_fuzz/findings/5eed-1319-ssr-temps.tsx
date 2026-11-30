// solid-fuzz seed 0x5eed, iteration 1319 (shrunk): an SSR root's temps are declared before its statement, not in a later function.
// An intended difference: docs/simplification.md step 16.
function C(){(<section s={/**/s?<p L={p}/>:l}></section>)}export function D(){return<s l={/*@static*/p&<section>{(<b/>)()}</section>}ref={l}/>}
