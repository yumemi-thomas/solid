// A nested root reads a `const` declared later in its scope folded (as Babel's `evaluate`
// does), not as a read in its temporal dead zone: `<span>x` in every mode.
export function A(props: { n: number }) {
  const el = <div>{props.n && <span>{late}</span>}</div>;
  const late = "x";
  return el;
}
