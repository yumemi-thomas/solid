// A textarea's default value (its `defaultValue`, else its `value`) is its content on the
// server, whatever it is: a string as JSX text (escaped, then trimmed as JSX text is), a value
// known at compile time as static text, anything else a hole that never reserves hydration ids.
// The DOM refuses a literal one.
declare const text: string;
declare function sig(): any;
const folded = "a < b";
export const literal = <textarea value="  a & b  " />;
export const lines = <textarea value={"x"} rows={3} />;
export const multiline = (
  <textarea
    value="first
      second"
  />
);
export const number = <textarea value={1.5} />;
export const binding = <textarea value={folded} />;
export const read = <textarea value={text} />;
export const reactive = <textarea class={sig()} value={sig()} />;
export const condition = <textarea value={sig() ? "a" : text} />;
export const marked = <textarea value={/*@static*/ sig()} />;
export const defaults = <textarea value={sig()} defaultValue={text} />;
export const empty = <textarea value={null} />;
export const nested = <form><textarea name="n" value={text} /><b>{sig()}</b></form>;
