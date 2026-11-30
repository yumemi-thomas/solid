// solid-fuzz seed 0x5eed, iteration 1455 (shrunk): a marked <Show> keeps the component (legacy
// lowered it). An intended difference: docs/simplification-batch-6.md, step 2c.
/*@static*/<Show when={a()}></Show>
