// solid-fuzz finding (seed 0x8, iteration 147237): at module level, a later declarator's root
// wraps its value in the `this` capture's arrow, which takes an earlier declarator's setup.
// The earlier setup now goes before the statement (simplification step 16).
let d = <p>{a}</p>,
  f = <b>{this}</b>;
