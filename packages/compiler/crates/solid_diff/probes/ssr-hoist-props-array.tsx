// A ref method reads `Array.isArray`; a binding named `Array` would change what `hoistProps`
// reads there, so the module falls back.
declare const Comp: any;
declare function sig(): any;
export function Refs(Array: any) {
  let el: any;
  return <Comp ref={el} a={sig()} />;
}
