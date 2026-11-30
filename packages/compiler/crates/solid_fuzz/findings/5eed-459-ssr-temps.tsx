// solid-fuzz seed 0x5eed, iteration 459 (shrunk): an SSR statement root's temps are declared
// before its statement. An intended difference: docs/simplification.md step 16.
function C(){(<section s={/**/s?<p L={p}/>:l}></section>)}export function D(){return<s l={/*@static*/<section>{(<b/>)()}</section>}ref={l}/>}
