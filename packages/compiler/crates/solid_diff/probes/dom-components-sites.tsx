import { store, useRef } from "./c";

const a = 1, b = <Comp ref={useRef()} x={a} />;
const c = 2, d = <Comp x={c} />;
export function f() {
  return <Comp ref={useRef()}>{store.a}</Comp>;
}
export function g() {
  return (<Comp />);
}
export const h = [<Comp ref={useRef()} />, <Comp />];
export class K {
  field = <Comp ref={useRef()} />;
  plain = <Comp />;
  arrow = () => <Comp ref={useRef()} />;
  plainArrow = () => <Comp />;
}
export default <Comp />;
export { b, d };
