// A hole before a value that folds through a binding keeps source order: the folded value is
// template text (as in Babel) and the hole takes it as its marker. Legacy inserted the value as
// a hole with no markers, so it rendered after the static text: `<p>!3 items</p>`.
import { createSignal } from "solid-js";
const unit = "items";
const n = 2;
export function Counter() {
  const [count] = createSignal(3);
  return <p>{count()}{` ${unit}`}{"!"}</p>;
}
export const textAfter = <p>{count()}{` ${unit}`}!</p>;
export const number = <p>{count()}{n}<b /></p>;
export const between = <p>a{count()}{unit}{count()}b</p>;
declare function count(): number;
