// Attribute serialization: quoting, spacing, normalization, dedupe, style merging, drops.
export const quoting = <div id="plain" title="two words" data-a="" data-b='q"uote' data-c="a=b" data-d="<lt>" data-e="&amp;" data-f="`tick`" />;
export const bare = <input disabled required data-flag />;
export const classes = <div class="  a
   b   c  " className="kept" />;
export const styles = <div style="color: red; margin : 0 ;" />;
export const styleMerge = <div style="color: red;" id="x" />;
export const styleFolded = <div style={"color: blue"} id="y" />;
export const duplicates = <div id="first" title="t" id="second" />;
export const dropped = <div $key="k" _hk="h" data-kept="yes" />;
export const namespaced = <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><use xlink:href="#a" /></svg>;
export const numbers = <div tabindex={-1} data-n={0.5} data-big={1e21} />;
export const quotedOnly = <div title={"only"} id="kept" />;
export const textContentWithChildren = <div textContent="dropped">children win</div>;
export const events = <button onclick="alert(1)" onClick={"string handler"}>x</button>;
export const entitiesInAttribute = <a title="a &amp; b &quot;q&quot; &#x41;" />;
export const svgPartial = <path d="M0 0L10 10" />;
export const svgWithXmlns = <g xmlns="http://www.w3.org/2000/svg"><circle r="1" /></g>;
export const mathPartial = <mi>x</mi>;
export const math = <math><mi>y</mi></math>;
export const custom = <my-element some-attr="1">custom</my-element>;
export const slot = <slot name="a" />;
export const customized = <button is="fancy-button">customized</button>;
export const link = <a href="/somewhere">link</a>;
export const formAction = <form action="/submit"><input name="q" /></form>;
export const both = <a is="fancy-link" href="/both">both</a>;
export const lazyFrame = <iframe src="/x" loading="lazy" />;
export const nestedLazy = <div><img src="a.png" loading={"lazy"} /></div>;
export const nestedCustomStatic = <div><span>before</span>text</div>;
