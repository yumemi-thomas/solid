// Fragments: `[]`, one child, or an array spanned like the fragment; dynamic children behind
// `memo` (a zero-argument call's callee, an inline condition), elements as their own templates.
declare const Comp: any, a: any, list: any;
declare function sig(): any;
export const empty = <></>;
export const one = <>text</>;
export const element = <><div>{sig()}</div></>;
export const several = <>a {a} {sig()} {sig() ? a : sig()} {a.b} {...list} {...sig()}<Comp /><p class="x">{a}</p><><i /></></>;
export function returned() {
  return <><span>{sig()}</span><b>{a}</b></>;
}
export const arrow = () => <><div>{sig()}</div></>;
