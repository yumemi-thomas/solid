// The same with a function body in a value written in place. Refused.
declare const x: any, foo: () => void;
export function inline() {
  return <div onclick={() => { foo(); }}>{x}</div>;
}
