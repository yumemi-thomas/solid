// A nested root in a hoisted root's setup is lowered at the end of the list: a binding learned
// later in that list may change what it sees, so the rebuild falls back.
export function A(props: { n: number }) {
  const el = <div>{props.n && <span>{late}</span>}</div>;
  const late = "x";
  return el;
}
