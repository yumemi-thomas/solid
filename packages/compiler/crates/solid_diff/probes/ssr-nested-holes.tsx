// Roots nested in a template's holes, lowered where the output puts them: a dynamic element in
// its thunk's `return` (its temps declared before it), others in place with their temps in the
// innermost function around them; a native element escaping leaves as it is (a template of one
// part is its name alone), a component or fragment it wraps.
declare const Comp: any, list: any, a: any, x: any, y: any, z: any;
export function element() {
  return <div>{<b>{x()}</b>}</div>;
}
export function component() {
  return <div>{<Comp a={x()} />}</div>;
}
export function conditions() {
  const v = <div>{a() ? <b>{x()}</b> : <i />}{a() && <b>{x()}</b>}{y() || <i />}</div>;
  return v;
}
export function mapped() {
  return <ul title={a() ? <b /> : "x"}>{list.map((i: any) => <li>{i}</li>)}</ul>;
}
export function fragments() {
  return <div>{<>{x()}<b /></>}{<><b>{z}</b></>}</div>;
}
export const generated = <div>{<b />}{<i>{z}</i>}</div>;
export const arrow = () => <section>{a() && <p>{x()}</p>}</section>;
