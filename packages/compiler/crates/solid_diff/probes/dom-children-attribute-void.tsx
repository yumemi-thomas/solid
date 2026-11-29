// solid-fuzz finding (seed 0xa, iteration 10219): a `children` expression on a void element stays
// an attribute and counts for `detectExpressions` (dev hydratable output keeps the checked walks).
function n() {
  <div s=""><div l=""><code><pre d=""></pre></code></div><form><input e="" children={s} /><button></button></form></div>;
}
