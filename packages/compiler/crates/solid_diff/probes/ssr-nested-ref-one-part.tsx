// A nested element that is the whole of its SSR template, with a ref: its temp is assigned
// before the template's name (legacy wrote the name alone and dropped the temp).
declare let r: any;
declare const cond: () => boolean;
export const a = <div>{<span ref={r} />}</div>;
export function f() {
  return <div>{<span ref={(el) => (r = el)} />}</div>;
}
export const c = <div>{cond() ? <b ref={r} /> : null}</div>;
