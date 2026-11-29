// A component child of a native element: lowered whole before the element's hole takes its
// name, escaped (raw in a `<script>`), its own templates' temps declared around the root.
declare const Comp: any, a: any, x: any;
declare function sig(): any;
declare function getRef(): any;
export function statement() {
  const v = <div>{sig()}<Comp><span>{x()}</span></Comp></div>;
  return v;
}
export function returned() {
  return <div><Comp a={1}>{a}<b>{x()}</b></Comp></div>;
}
export function withRef() {
  return <div><Comp ref={getRef()} /></div>;
}
export const raw = <script><Comp /></script>;
export const inExpression = [<section><Comp v={1} />text</section>];
