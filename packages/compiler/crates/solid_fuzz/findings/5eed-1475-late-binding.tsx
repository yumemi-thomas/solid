// solid-fuzz seed 0x5eed, iteration 1475 (shrunk): a nested root reads a later `const` through
// scoping, folded. An intended difference: simplification-batch-4.md (static values).
function A(s:{}){<div>{r&<span>{late}</span>}</div>
const late=""}
