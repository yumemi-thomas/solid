// Hydratable SSR: each top-level template's key is its first temp, holes of an element with
// several children are boxed in markers, a hole that renders nodes later is scoped.
declare const Comp: any;
declare function sig(): any;
declare const label: string, items: any[];
export const keyed = <div id="a">static</div>;
export const one = <p>{sig()}</p>;
export const several = (
  <ul>
    <li>first</li>
    {sig()}
    <Comp />
    {label}
    {() => sig()}
    {items.map(i => <li>{i}</li>)}
    {sig() ? <b /> : null}
    {sig() + 1}
  </ul>
);
export function Statement() {
  const view = <section>{sig()}</section>;
  return view;
}
export const fragment = (
  <>
    <i>{sig()}</i>
    <Comp>
      <b>{label}</b>
    </Comp>
  </>
);
export const server = <div $ServerOnly>{sig()}</div>;
