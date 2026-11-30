// solid-fuzz seed 0x5eed, iteration 1157 (shrunk): `a < b` left of `>`; legacy printed `P < "div" > {}`,
// which reads as type arguments. An intended difference: docs/simplification-batch-3.md step 2.
PolymorphicProps < "div" > {};
