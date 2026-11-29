// solid-fuzz finding (seed 0x5eed): an arrow called in place takes its temps as parameters,
// with the `this` capture at the top of the block its body becomes.
(() => <p>{this}</p>)()();
function f() {
  (() => <b>{this}</b>)();
}
