// An empty value that folds (through a binding or as written) renders nothing, so it is not a
// child at all, as in Babel: the holes around it keep source order and their markers. Legacy
// kept it in a run of holes and inserted it, so `{count()}{blank}{"!"}` rendered `!3`.
import { createSignal } from "solid-js";
const blank = "";
export function Counter() {
  const [count] = createSignal(3);
  return <p>{count()}{blank}{"!"}</p>;
}
export const literal = <div>{count()}{""}tail</div>;
export const between = <p>{count()}{blank}{count()}</p>;
export const element = <p>{count()}{blank}<b /></p>;
export const component = <video>{count()}{""}<Other /><c /></video>;
export const text = <p>a{blank}b{count()}</p>;
export const alone = <p>{blank}</p>;
declare function count(): number;
declare function Other(): any;
