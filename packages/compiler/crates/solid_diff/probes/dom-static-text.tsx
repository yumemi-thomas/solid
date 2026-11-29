// Text: entities, whitespace trimming, unicode, escaping, static expressions, <pre> newlines.
export const entities = <p>a &amp; b &lt; c &gt; d &nbsp; &copy; &#169; &#xA9;</p>;
export const raw = <p>3 &gt; 2 & so on {"1 < 2"}</p>;
export const whitespace = (
  <div>
    leading
       indented   text
    {" "}
    <span>  spaced  </span>   trailing
  </div>
);
export const onlySpace = <div>   </div>;
export const lines = <p>
  first line

  second line
</p>;
export const unicode = <p>héllo wörld — 日本語 😀 🚀 ‮rtl</p>;
export const strings = <p>{"string"} {'quoted'} {`template`} {1} {1.5} {-2} {1e21} {0.000001}</p>;
export const escaped = <p>{"<b>&amp;</b>"} {"`tick` ${x}"} {"back\\slash"}</p>;
export const folded = <p>{"a" + "b"} {1 + 2} {"n" + 1} {`a${"b"}${2}`} {typeof 1} {typeof "x"} {10 / 4}</p>;
export const globals = <p>{NaN} {Infinity} {-Infinity}</p>;
export const comments = <p>a{/* comment */}b{/** doc */}</p>;
export const pre = <pre>{"\n"}<b>kept</b></pre>;
export const preText = <pre>
  text
</pre>;
export const listing = <listing>{"\n"}</listing>;
export const textarea = <textarea>content</textarea>;
export const nestedPre = <div><pre>{"\n"}<i>x</i></pre></div>;
export const adjacent = <p>one{"two"}three<b>four</b>{"five"}</p>;
