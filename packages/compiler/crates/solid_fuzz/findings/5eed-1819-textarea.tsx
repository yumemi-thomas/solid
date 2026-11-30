// solid-fuzz seed 0x5eed, iteration 1819 (shrunk): a boolean textarea default value is empty content, not a `{true}` hole.
// An intended difference: docs/simplification-batch-4.md, textarea.
<textarea defaultValue={false}/>
