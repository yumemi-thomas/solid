// A fragment root whose value is its one child, a root as written: the SSR splicer lowers `<b />`
// where it puts the value (legacy's walk lowered it in a later pass, after `<li />`).
f(<>{<b />}</>, <li />);
