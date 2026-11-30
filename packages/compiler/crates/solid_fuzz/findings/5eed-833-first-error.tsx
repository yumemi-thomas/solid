// solid-fuzz seed 0x5eed, iteration 833 (shrunk): the rebuild reports the first compile error;
// legacy the last. An intended difference: docs/simplification.md step 5.
(<view s={<v/>}t={<p classList={{}}/>}><span/></view>)
