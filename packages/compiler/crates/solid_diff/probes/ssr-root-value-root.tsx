// A fragment root whose value is its one child, a root as written: legacy's SSR walk lowers
// `<b />` in a later pass (after `<li />`); the splicer would leave it raw. Refused.
f(<>{<b />}</>, <li />);
