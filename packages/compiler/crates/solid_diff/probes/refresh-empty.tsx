import { createSignal } from "solid-js";
export const count = createSignal(0);
export function helper(a, b) {
  return a + b;
}
export default () => <div />;
const lower = () => <span />;
