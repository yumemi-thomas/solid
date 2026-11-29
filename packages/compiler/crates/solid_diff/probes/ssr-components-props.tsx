// Component calls and their props: `Comp(props)` (`createComponent` with source names), props
// in source order, getters, inline conditions, inlined calls, spreads, refs and built-ins.
import { For } from "solid-js";
declare const Comp: any, Ui: any, a: any, b: any, c: any, x: any, rest: any, list: any;
declare function sig(): any;
declare function getRef(): any;
let el: any;
const obj: any = {};
export const bare = <Comp />;
export const literals = <Comp s="a &amp; b" n={1} t={true} d ns:k="v" />;
export const getters = <Comp v={sig()} m={x.y} />;
export const conditions = <Comp c={a() ? b() : c} l={a() && b()} o={a() || b()} />;
export const inlined = <Comp i={(() => { const v = sig(); return v; })()} e={(() => sig())()} />;
export const spreads = <Comp {...rest} a="1" {...x} />;
export const dynamicSpread = <Comp {...sig()} />;
export const refs = [<Comp ref={el} />, <Comp ref={getRef()} />, <Comp ref={obj.el} />, <Comp ref={(r: any) => r} />, <Comp ref="s" />, <Comp ref />];
export const members = <Ui.Button.Big label="x" />;
export const builtIn = <For each={list} />;
export const keys = <Comp class="a" default={1} get={sig()} />;
