// solid-fuzz finding (seed 0xc, iteration 20607): the `this` capture's arrow around an earlier
// declarator's root takes a later declarator's setup. Refused as a stolen setup.
let d = <p>{this}</p>,
  f = <b>{s}</b>;
