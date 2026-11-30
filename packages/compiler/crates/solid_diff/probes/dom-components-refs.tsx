import { useRef, holder } from "./r";

const constRef = useRef();
let letRef;
export const a = <Comp ref={constRef} />;
export const b = <Comp ref={(el) => (letRef = el)} />;
export const c = <Comp ref={[constRef, letRef]} />;
export const d = <Comp ref={useRef()} />;
export const e = <Comp ref={letRef} />;
export const f = <Comp ref={holder.el} />;
export const g = <Comp ref={holder["el"]} />;
export const h = <Comp ref={holder?.el} />;
export const i = <Comp ref={letRef!} />;
export const j = <Comp ref={letRef as any} />;
export const k = <Comp ref={holder.el satisfies unknown} />;
export const l = <Comp ref="dropped" />;
export const m = <Comp ref />;
export const n = <Comp ref={holder.get().el} ref2={1} />;
// o: `ref={holder?.a.b}` is a compile error (dom-error-ref-optional-deep.tsx).
function F() {
  const local = useRef();
  return <Comp ref={useRef()} x={local}><Inner ref={holder.inner} /></Comp>;
}
export { F };
