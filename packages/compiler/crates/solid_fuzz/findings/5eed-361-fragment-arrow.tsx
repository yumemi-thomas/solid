// solid-fuzz seed 0x5eed, iteration 361 (shrunk): a fragment class arrow's `this` capture goes in the
// arrow; legacy never declared it. An intended difference: docs/simplification.md step 6.
export class{d=()=><>{this}</>}
