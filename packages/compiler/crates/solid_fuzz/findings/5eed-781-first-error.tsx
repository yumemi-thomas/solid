// solid-fuzz seed 0x5eed, iteration 781 (shrunk): two errors in one root; legacy reported the last, the rebuild the first.
// An intended difference: docs/simplification.md step 5.
(<view s={<v/>}t={<p classList={{}}/>}><span/></view>)
