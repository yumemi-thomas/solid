// solid-fuzz finding (seed 0x1): at module level each declarator's root is wrapped in its `this`
// capture arrow; legacy's walk enters the first one before the statement's setup is placed, and
// it took the later root's temps too; each arrow now declares its own (step 16).
let d = <p>{this}</p>,
  f = <b>{this}</b>;
