// SSR's static text: entities as written, folded values escaped, raw text, ASCII conversion.
const css = "a > b { content: '&' }";
const code = "if (a < b && c) {}";
const amp = "x & y < z";
export const entities = <p>&nbsp;&lt;tag&gt; &amp; "quotes" 'single'</p>;
export const folded = <p>{amp} {1 + 2} {"<b>"}</p>;
export const style = <style>{css}</style>;
export const script = <script>{code}</script>;
export const svgStyle = (
  <svg>
    <style>{css}</style>
  </svg>
);
export const foreignObject = (
  <svg>
    <foreignObject>
      <style>{css}</style>
    </foreignObject>
  </svg>
);
export const unicode = <p title="→ café">Next → café 🚀</p>;
export const unicodeAgain = <p title="&#8594; café">Next &#8594; café &#128640;</p>;
export const comment = <div>{"<!-- → -->"}</div>;
export const noscript = (
  <noscript>
    <p>no js</p>
  </noscript>
);
export const pre = (
  <pre>
    line
  </pre>
);
export const textarea = <textarea>content</textarea>;
