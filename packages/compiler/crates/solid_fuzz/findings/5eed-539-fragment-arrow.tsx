// solid-fuzz seed 0x5eed, iteration 539 (shrunk): a fragment class arrow capturing `this`; legacy
// declared the capture outside the arrow. An intended difference: docs/simplification.md step 6.
class{$=()=><><u>{this.b}</u><i/></>}