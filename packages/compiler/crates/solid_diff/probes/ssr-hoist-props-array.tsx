// A ref method reads `Array.isArray`, the global: a binding named `Array` is never what
// `hoistProps` captures for it (legacy captured it).
declare const Comp: any;
declare function sig(): any;
export function Refs(Array: any) {
  let el: any;
  return <Comp ref={el} a={sig()} />;
}
export function MemberRef(o: any, Array: any) {
  return <Comp ref={o.el} a={sig()} />;
}
