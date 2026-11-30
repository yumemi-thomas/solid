// solid-fuzz seed 0x5eed, iteration 397 (shrunk): an SSR statement root's ref and value temps are declared before its statement.
// An intended difference: docs/simplification.md step 16.
import{}from""
export const r:t<{}>=s=>{(()=>{({})});return(<div ref={r}s=""><div n={e=>{(e)}}><t s=""/></div></div>)}
