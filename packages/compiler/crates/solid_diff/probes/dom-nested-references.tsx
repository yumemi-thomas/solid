// Nested elements that need a reference without any hole: custom elements, customized
// built-ins and slots (owner context), and `a[href]`/`form[action]` (element claim).
declare const value: () => string;
export const custom = <div><my-element>inner</my-element></div>;
export const slot = <div><slot name="x" /></div>;
export const customized = <ul><li is="fancy-item">item</li></ul>;
export const link = <nav><a href="/home">home</a><a href="/about">about</a></nav>;
export const form = <section><form action="/go"><input name="q" /></form></section>;
export const both = <div><a is="x-link" href="/both">both</a>text</div>;
export const deep = <div><p><span><my-element>deep</my-element></span></p></div>;
export const withHole = <div><my-element>{value()}</my-element><a href="/x">{value()}</a></div>;
export const linkWithoutHref = <div><a name="anchor">plain</a></div>;
export const customAfterText = <p>before <x-tag>tag</x-tag> after</p>;
