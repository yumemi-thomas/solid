// The printer keeps the parentheses that make these operands read back: JSX in a comparison or
// under `!` (kept as JSX by the passes before the JSX transform), a comparison on the left of a
// comparison, and `as` before `<`. Legacy printed `<a /> < b`, `a < b > c` and `x as T < y`.
declare const b: number, c: number, x: unknown, y: number;
type T = number;
export const one = (<a />) < b;
export const two = b > (<i />);
export const three = (<a />)!;
export const four = (b < c) > c;
export const five = (x as T) < y;
export const six = (x satisfies unknown as T) < y;
export function Seven() {
  return <p>{(b < c) >= c}</p>;
}
