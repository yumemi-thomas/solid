// solid-fuzz seed 0x5eed, iteration 417 (shrunk): a value that folds to "" is no child, so the
// hole keeps its marker; legacy inserted it as a hole. An intended difference: simplification-batch-6.md step 1.
const blank=""
function r(){}t=<p>{t()}{blank}<b/></p>
