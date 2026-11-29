// A native element with a spread is one `ssrElement` call: its props sources in order (a lone
// spread as it is, a dynamic one behind a thunk or as its callee), the static attributes after
// the last spread baked into markup with their keys skipped, refs that run setup in the markup
// thunk, and its children (text, static expressions as templates of one part, holes escaped,
// native children lowered in place, components escaped).
declare const props: any, rest: any, label: string, n: number;
declare function sig(): any;
declare function attrs(): any;
declare function tooltip(): any;
declare let el: any;
declare const Comp: any;
export const lone = <div {...props} />;
export const loneDynamic = <div {...attrs()} />;
export const loneThunk = <div {...sig().attrs} ref={el} />;
export const marked = <div {...(/*@static*/ sig())} />;
export const tail = <li {...props} class="row  wide" data-kind="item" hidden={false} tabIndex={0} />;
export const head = <li class="row" data-kind="item" {...props} />;
export const mixed = <li {...props} class="row" data-id={sig()} title={label}>{label}</li>;
export const several = <div id="a" {...props} title={sig()} {...rest} aria-label="x" onClick={sig} />;
export const dropped = <input {...props} onInput={sig} prop:value={sig()} $key={n} children="c" />;
export const childrenProp = <div {...props} children={sig()} />;
export const key = <div {...props} $key="k" />;
export const keyBefore = <div $key={sig()} {...props} />;
export const content = <textarea {...props} value={sig()} innerHTML="<b>" $ServerOnly />;
export const anchor = <a {...props} href="/x" target="_blank" class="link" />;
export const unicode = <p {...props} title="café ☕" data-x="✓">ü</p>;
export const literals = <p {...props} a={"s"} b={1.5} c={true} d={`t`} e={<b />} />;
export const refs = <div {...props} ref={tooltip()} class="x" />;
export const refsDynamic = <div {...props} ref={tooltip()} title={sig()} />;
export const refsOnly = <div {...props} ref={tooltip()} ref={el} />;
export const children = (
  <section {...props}>
    text &amp; more {"static"} {1 + 1} {sig()} {label}
    <b class={sig()}>{sig()}</b>
    <i {...rest}>{sig()}</i>
    <Comp a={sig()} />
    {[...rest]}
    {sig() ? <b /> : <i />}
  </section>
);
export const select = <select {...props}>{sig()}</select>;
export const raw = <style {...props}>{"a > b"}</style>;
export const foreign = <svg {...props}><style>{"a > b"}</style></svg>;
export const inTemplate = <div class="t"><span {...props}>{sig()}</span><b>{sig()}</b></div>;
export function InComponent() {
  return (
    <Comp>
      <div {...props} title={sig()}>{sig()}</div>
    </Comp>
  );
}
export const inFragment = <><div {...props} /><span {...rest} /></>;
export function Hoisted(p: any) {
  const id = p.id;
  return <div {...p} title={id + sig()} data-x={sig()} />;
}
export function Statement() {
  return <div {...props}>{sig()}<b>{sig()}</b></div>;
}
