// solid-fuzz seed 0x5eed, iteration 840 (shrunk): a lowered <Show> with a static `when` (no longer
// refused) whose fallback's ref temp SSR keeps. An intended difference: docs/simplification.md step 9.
(()=><><button><Show when={""}fallback={<summary x={0}ref={l}></summary>}>{(v)><slot></slot>}</Show><g><h1 l={l&<b/>}>{/**/}</h1></g>{/**/}</button></>,y)
export const v=<span><b>{/ /}</b><r r={<e/>}/><b k={[]}></b></span>