// solid-fuzz seed 0x5eed, iteration 1999 (shrunk): two removed `classList` attributes; legacy
// reported the last error, the rebuild the first. An intended difference: docs/simplification.md step 5.
export const a=<v classList={{}}/>,d=<b classList={{}}/>