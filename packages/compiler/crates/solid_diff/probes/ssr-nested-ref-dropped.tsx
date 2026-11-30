// A nested element of one template part with a ref, where escaping leaves it as it is: legacy
// writes the template's name before placing its temps and drops them (the ref's name taken).
declare const r: any;
declare function use(el: any): void;
export const hole = <main>{<p ref={r}>target</p>}</main>;
export const thunk = <main>{() => <p ref={(el) => use(el)}>target</p>}</main>;
export const twoRefs = <main>{<p ref={r} ref={use}>target</p>}</main>;
export const withHole = <main>{<p ref={r}>{r.x}</p>}</main>;
export const inFragment = <main>{<><p ref={r} /></>}</main>;
export const inComponent = <Comp>{<p ref={r} />}</Comp>;
export function F() {
  return <section>{<i ref={r} />}{r.y}</section>;
}
