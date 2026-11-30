// solid-fuzz seed 0x5eed, iteration 1529 (shrunk): several compile errors; the rebuild reports the
// first, legacy the last. An intended difference: docs/simplification.md step 5.
(<view s={<div classList={{}}/>}><li a=""s={{n:/**/a,"":e}}><h1></h1></li><s/></view>)
