// solid-fuzz seed 0x5eed, iteration 329 (shrunk): a hoisted ref method reads `Array.isArray`;
// legacy captured a module binding named `Array`. An intended difference: docs/simplification.md step 10.
declare const Comp: any;
declare function sig(): any;
export function Refs(Array: any) {
  let el: any;
  return <Comp ref={el} a={sig()} />;
}
export function MemberRef(o: any, Array: any) {
  return <Comp ref={o.el} a={sig()} />;
}
