// Statement positions: the temps as one `var` before the statement, the declarators before a
// root split off first.
declare const a: any, b: any;
const first = <p>{a}</p>;
const x = 1, second = <p>{x}{b}</p>, y = 2;
let p = 1, third = <p>{a}</p>, fourth = <i id={b} />, fifth = <b>{p}</b>;
export const exported = 1, sixth = <p>{a}</p>;
function returns() {
  return <section title={a}>{b}</section>;
}
function returnsStatic() {
  return <section title={a}>static</section>;
}
const viaTs = <p>{a}</p> as unknown;
