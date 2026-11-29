// Component children: text, static and dynamic expressions, spreads, elements, components and
// fragments, one or several; the temps of the templates lowered inside declared around the root.
declare const Comp: any, Other: any, a: any, x: any, list: any;
declare function sig(): any;
export const text = <Comp>hello &amp; bye</Comp>;
export const staticChild = <Comp>{a}</Comp>;
export const dynamicChild = <Comp>{sig()}</Comp>;
export const condition = <Comp>{sig() ? a : sig()}</Comp>;
export const spreadChild = <Comp>{...list}</Comp>;
export const dynamicSpread = <Comp>{...sig()}</Comp>;
export const element = <Comp><div class="a">{sig()}</div></Comp>;
export const staticElement = <Comp><b>static</b></Comp>;
export const component = <Comp><Other a={1} /></Comp>;
export const fragment = <Comp><>a{sig()}</></Comp>;
export const several = <Comp>a {sig()} <b>{x}</b>{a}<Other /></Comp>;
export const whitespace = <Comp> {"\n"}
  {sig()}</Comp>;
export const filtered = <Comp>  
  {sig()}</Comp>;
export function inFunction() {
  return <Comp><p>{sig()}</p><span title={x()}>{a}</span></Comp>;
}
export const arrow = () => <Comp><p>{sig()}</p></Comp>;
export function nested() {
  const v = <Comp><Other><i>{sig()}</i></Other></Comp>;
  return v;
}
