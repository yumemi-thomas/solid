// Closing-tag omission: last children, nested contexts, always-closed elements, void elements.
export const list = <ul><li>one</li><li>two <b>bold</b></li><li>three</li></ul>;
export const table = (
  <table>
    <thead><tr><th>a</th><th>b</th></tr></thead>
    <tbody><tr><td>1</td><td>2</td></tr></tbody>
  </table>
);
export const paragraphs = <div><p>first</p><p>second <span>inline</span></p></div>;
export const voids = <div><br /><hr /><img src="a.png" alt="" /><input type="text" /><wbr /></div>;
export const lastVoid = <p>text<br /></p>;
export const voidRoot = <input type="checkbox" checked />;
export const form = <form><label>name <input name="n" /></label><button>go</button></form>;
export const inline = <span><a>link</a><em>em</em><i>i</i></span>;
export const svg = <svg viewBox="0 0 10 10"><g><rect width="1" height="1" /><foreignObject><div><p>x</p></div></foreignObject></g></svg>;
export const deep = <div><section><article><header><h1>title</h1></header><p>body</p></article></section></div>;
export const empty = <div></div>;
export const selfClosed = <div />;
export const noscript = <noscript><p>enable js</p></noscript>;
export const nestedNoscript = <div><noscript><p>x</p></noscript><p>after</p></div>;
export const template = <template><div>tpl</div></template>;
export const voidWithChildren = <div><br>ignored</br></div>;
