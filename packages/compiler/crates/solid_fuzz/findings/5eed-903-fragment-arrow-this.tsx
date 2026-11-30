// solid-fuzz seed 0x5eed, iteration 903 (shrunk): a fragment class arrow's `this`; legacy never
// declared the capture, the rebuild declares it in the arrow. An intended difference: docs/simplification.md step 6.
export class{d=()=><>{this}</>}
