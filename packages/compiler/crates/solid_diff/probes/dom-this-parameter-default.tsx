// A root in a function's parameters that reads `this`: the parameters do not see the function's
// body, so the capture goes around the root's value (a function's own `this`), or joins the
// capture outside an arrow (the arrow's `this` is the one around it).
import { store } from "./s";

export function plain(this: { x: string }, a = <b>{this.x}</b>) {
  return <p>{a}{store.a}</p>;
}
export class Methods {
  z = "z";
  method(a = <u>{this.z}</u>) {
    return a;
  }
  outer() {
    const inner = (a = <i>{this.z}</i>) => <em>{a}</em>;
    return inner();
  }
}
export const arrow = (a = <s>{this}</s>) => a;
