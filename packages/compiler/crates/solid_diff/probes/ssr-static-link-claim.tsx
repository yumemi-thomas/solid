// An anchor that may link to the current page gets a link-claim hole after its attributes: a
// static one's link attributes are a hoisted object (one per set of entries), a dynamic one's
// values are assigned to temps its hole reads, behind a groupable thunk when one is reactive.
declare const url: string, rel: any;
declare function path(): string;
declare function sig(): any;
declare const Comp: any;
export const claim = <a href="/about">about</a>;
export const same = <a href="/about">again</a>;
export const marked = <a href="https://example.com/" target link rel="noopener" aria-label="x">x</a>;
export const numeric = <a href={1} target={true}>n</a>;
export const read = <a href={url}>read</a>;
export const reactive = <a href={path()} rel={rel} class={sig()}>reactive</a>;
export const template = <a href={`/u/${path()}`}>template</a>;
export function Nested() {
  const el = <a href={path()} title={sig()}>{sig()}</a>;
  return <Comp>{el}<a href={url}><b>{sig()}</b></a></Comp>;
}
