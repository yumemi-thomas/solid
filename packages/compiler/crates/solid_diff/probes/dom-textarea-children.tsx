// A textarea's default value replaces its children (the DOM's literal one, the server's any but
// `null`): holes, elements, components and the roots in them are dropped, never lowered, and so
// is a `children` attribute the DOM would promote.
declare function sig(): any;
declare const text: string;
export const hole = <textarea value="kept">{sig()}</textarea>;
export const elements = (
  <textarea defaultValue="d">
    <b class={sig()}>{text}</b>
    <Comp a={sig()}>{<i>{sig()}</i>}</Comp>
    {sig() && <u>{text}</u>}
  </textarea>
);
export const runtime = <textarea value={sig()}>{<em>{sig()}</em>}</textarea>;
export const attribute = <textarea value="v" children={<s>{text}</s>} />;
export function F() {
  return (
    <div>
      <textarea value="t">{this.x}</textarea>
      <p>{sig()}</p>
    </div>
  );
}
