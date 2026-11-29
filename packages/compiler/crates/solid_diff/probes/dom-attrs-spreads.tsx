// Spreads on native elements: one props value for the runtime's `spread`, attributes in
// source order around the spreads, refs after it, in every option set.
declare const props: any, other: any, sig: () => string, x: any, results: () => any;
declare let el: HTMLElement;
const C = "c";
export const lone = <div {...props} />;
export const dynamic = <div {...props.rest} />;
export const callee = <div {...results()} />;
export const marked = <div {/*@static*/ ...props.rest} />;
export const markedAfter = <div {.../*@static*/ props.rest} />;
export const around = <div id="a" {...props} title={sig()} data-x={x} hidden {...other} class="b" />;
export const prefixed = <input prop:value={sig()} prop:title={x} aria:label="l" {...props} />;
export const refs = <div ref={el} {...props} ref={(e) => (el = e)} />;
export const keys = <div $key="k" _hk="h" {...props} xmlns="http://www.w3.org/1999/xhtml" />;
export const children = <div {...props} children={sig()} />;
export const withChildren = <div {...props}>text {sig()}</div>;
export const style = <div {...props} style="color: red" />;
export const styleExpression = <div {...props} style={{ color: sig() }} />;
export const styleBare = <div {...props} style />;
export const link = <a {...props}>go</a>;
export const form = <form {...props} action="/x" />;
export const nested = <p><span>a</span><b {...props} /><i title={C} /></p>;
export const custom = <my-element {...props} />;
export const svg = <path {...props} d="M0" />;
export const entities = <div {...props} title="a &amp; b" />;
export const fold = <div {...props} title={C + "x"} />;
export const handler = <div {...props} onClick={() => sig()} />;
