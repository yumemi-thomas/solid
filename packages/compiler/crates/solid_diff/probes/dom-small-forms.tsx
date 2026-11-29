// Forms the rebuild refused before: a component ref through `satisfies`, a component's
// fragment child of one value, class property arrows whose body is not an element (lowered
// after the class, out of document order), the `children` attribute as the child, and an
// entity for the line break a leading `<pre>` line drops.
declare const Comp: any, x: any, y: () => string, f: (v: any) => any;
declare let el: any;
export const ref = <Comp ref={el satisfies any} />;
export const single = <Comp><>{x}</></Comp>;
export const nestedSingle = <Comp><><>{y()}</></></Comp>;
export class Fields {
  fragment = () => <><b />{x}</>;
  call = () => f(<i>{y()}</i>);
  element = () => <p>{y()}</p>;
  plain = <u>{x}</u>;
}
export const after = <s>{y()}</s>;
export const children = <div children={x} />;
export const childrenText = <div children="text &amp; <b>" />;
export const childrenReset = <div children={y()} textContent="t" />;
export const childrenAgain = <div textContent={y()} children="later" />;
export const childrenLast = <div children="a" children={y()} />;
export const childrenIgnored = <div children={x}>real</div>;
export const childrenVoid = <input children={x} />;
export const childrenNested = <p><span children="s" /><b children={y()} />{y()}</p>;
export const pre = <pre>&#10;{x}</pre>;
export const listing = <listing>&NewLine;text</listing>;
export const preEntity = <pre>
&amp;x</pre>;
