// SSR's static attributes: keys renamed and dropped, stateful defaults, dedupe, values.
const n = 5;
const label = "a  b\n  c";
export const keyed = <li $key="row-1" id="x">keyed</li>;
export const serverOnly = <div $ServerOnly title="kept">server only</div>;
export const serverOnlyValued = <div $ServerOnly="yes" $ServerOnly2={1}>valued</div>;
export const props = <input prop:value="dropped" prop:checked={true} type="text" />;
export const events = <button onClick={() => alert(1)} onMouseOver={handler} type="button">go</button>;
export const lowercaseEvent = <button onclick="run()">lowercase</button>;
export const defaults = <input defaultValue="a" defaultChecked />;
export const both = <input value="a" defaultValue="b" />;
export const muted = <video defaultMuted src="v.mp4" />;
export const option = (
  <select name="s">
    <option value="1" selected>one</option>
    <option defaultSelected>two</option>
  </select>
);
export const dedupe = <div title="first" id="a" title="second" />;
export const values = (
  <div
    bare
    empty=""
    yes={true}
    no={false}
    num={1.5}
    big={1e21}
    tiny={0.0000001}
    neg={-0}
    folded={n * 2}
    joined={`${label}!`}
    class={"  one   two  "}
    style="color : red;  margin: 0 "
    title={'a"b<c&d'}
    data-label={label}
  />
);
export const svg = (
  <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
    <path d="M0 0" />
  </svg>
);
export const standalone = <circle cx={1} cy="2" r="3" />;
