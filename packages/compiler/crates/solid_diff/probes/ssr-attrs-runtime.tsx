// Runtime attributes: escaped values in place or behind thunks, nullable class and style,
// quoted template literals, groups of thunks, stateful properties last, refs evaluated.
declare const a: any, b: any, s: () => string, t: () => string;
let r: any;
export const inline = <div id={a} title={b} />;
export const dynamic = <div id={s()} />;
export const group = <div id={s()} title={t()} />;
export const groups = <div><span id={s()} title={t()} />{a}<span id={t()} lang={s()} data-x={s()} /></div>;
export const gap = <div id={s()} title={a} lang={t()} />;
export const nested = <div id={s()}><b title={t()} /></div>;
export const classes = <div class={a} />;
export const classDynamic = <div class={s()} style={t()} />;
export const classArray = <div class={["x", { y: a }]} />;
export const quoted = <div title={`a "${a}" <b>`} data-x={`${s()}!`} />;
export const marked = <div id={/*@static*/ s()} />;
export const stateful = <input value={s()} id={t()} checked={s()} />;
export const defaults = <input defaultValue={s()} />;
export const bothDynamic = <input value={s()} defaultValue={t()} />;
export const video = <video muted={s()} />;
export const refs = <div ref={r}><span ref={(el) => (r = el)} id={s()} /></div>;
export const nullish = <div title={null} lang={undefined} />;
export const fnValue = <div onclick={() => a} data-cb={function () { return b; }} />;
export const bigint = <div data-n={10n} />;
export const namespaced = <svg><use xlink:href={a} /></svg>;
