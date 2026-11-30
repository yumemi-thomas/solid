// solid-fuzz seed 0x5eed, iteration 1309 (shrunk): a fragment under an object in a condition branch
// is a value of its own, so the universal test is memoized (legacy read it as static). An
// intended difference: universal-condition-branch-fragment-value.tsx.
<view>{e.a?{v:<></>}:l}</view>
