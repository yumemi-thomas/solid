// solid-fuzz seed 0x5eed, iteration 43 (shrunk): a spread element's call writes `undefined`;
// legacy captured a module binding of that name. An intended difference: docs/simplification.md step 10.
function T() { const undefined = (() => {})(<Show n={d()}><li {...s} /></Show>); }
