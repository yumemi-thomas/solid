// A textarea's literal default value is its content in the DOM too: a string as JSX text
// (escaped, then trimmed as JSX text), a number or string folded as a static expression; text
// children are dropped.
declare const text: string;
declare function sig(): any;
const folded = "a < b";
const count = 3;
export const literal = <textarea value="  a & b &lt; c  " />;
export const expression = <textarea value={"x & <y>"} rows={3} />;
export const multiline = (
  <textarea
    value="first
      second"
  />
);
export const number = <textarea value={1.5} />;
export const negative = <textarea value={-2} />;
export const binding = <textarea value={folded} />;
export const counted = <textarea value={count} />;
export const template = <textarea value={`t ${count}`} />;
export const empty = <textarea value="" />;
export const defaults = <textarea defaultValue="d" value={sig()} />;
export const dropped = <textarea value="kept">dropped text</textarea>;
export const nested = (
  <form>
    <textarea name="n" value="static" />
    <b>{sig()}</b>
    <textarea value="dynamic sibling" class={sig()} />
    {text}
  </form>
);
export const deep = (
  <div>
    <section>
      <textarea value="inner" />
    </section>
    <i onClick={() => sig()}>{text}</i>
  </div>
);
export const content = <textarea value="first" textContent={sig()} />;
export const twice = <textarea value="one" value="two" />;
