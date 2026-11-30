// solid-fuzz seed 0x5eed, iteration 179 (shrunk): a fragment class arrow's `this` capture goes in
// the arrow. An intended difference: docs/simplification.md step 6.
export class{d=()=><>{this}</>}
