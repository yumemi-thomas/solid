// Element and component refs in universal output (inventory §3).
import { useRef, holder } from "./r";

const constRef = useRef();
let letRef;
export const callable = <view ref={constRef} />;
export const fn = <view ref={(el) => (letRef = el)} />;
export const array = <view ref={[constRef, letRef]} />;
export const assignable = <view ref={letRef} />;
export const member = <view ref={holder.el} />;
export const other = <view ref={useRef()} />;
export const cast = <view ref={letRef!} />;
export const two = <view ref={constRef} ref={letRef} />;
export const withProps = <view a="1" ref={letRef} b={2} />;
export const component = <Comp ref={holder.a ? holder.b : holder.c} />;
export const literal = <Comp ref="x" />;
