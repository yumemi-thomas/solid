// solid-fuzz seed 0x5eed, iteration 465 (shrunk): hoistProps does not capture a local `Array` for
// the builder's own; legacy did. An intended difference: docs/simplification.md step 10.
function s(){}export function f(Array:y){return<C ref={l}a={g()}/>}
