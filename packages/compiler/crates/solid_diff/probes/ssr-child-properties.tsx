// The child properties (`innerHTML`, `textContent`, `innerText`, `children`): without JSX
// children the last one with a value is the content (a `children` on a void element is
// dropped), any `innerHTML` leaves the children unescaped, a literal is written into the markup
// (`innerHTML`'s opaque to `validate`), anything else is a hole, a `textContent` one groupable
// with the attribute thunks beside it. Hydratable output writes a `textContent` as
// `value || " "`.
declare const html: string, text: string, n: number;
declare function sig(): any;
declare const Comp: any;
const folded = "a & b";
export const inner = <div innerHTML="<b>bold</b>" />;
export const innerDynamic = <div innerHTML={html} />;
export const innerReactive = <div class={sig()} innerHTML={sig()} />;
export const content = <span textContent={text} />;
export const contentReactive = <span title={sig()} textContent={sig()} />;
export const contentLiteral = <span textContent="x < y" />;
export const contentEmpty = <span textContent="" />;
export const contentNumber = <span textContent={0} />;
export const contentFolded = <span textContent={folded} />;
export const innerTextValue = <p innerText={sig()} />;
export const childrenAttribute = <div children={sig()} />;
export const childrenText = <div children="a &amp; b" />;
export const childrenFunction = <div children={() => sig()} />;
export const childrenCondition = <div children={sig() ? <b /> : text} />;
export const last = <div textContent={text} innerHTML={html} />;
export const lastChildren = <div innerHTML={html} children={sig()} />;
export const lastWins = <div children={sig()} textContent="t" children={text} />;
export const withChildren = <div innerHTML={html}>{sig()}<b>{text}</b><Comp /></div>;
export const ignored = <div textContent={sig()}> </div>;
export const bare = <div innerHTML textContent="kept" />;
export const bareLast = <div textContent="kept" innerHTML />;
export const voidChildren = <input textContent="t" children={sig()} />;
export const raw = <style textContent={"a > b"} />;
export const nested = (
  <ul>
    <li textContent={sig()} />
    <li innerHTML={html} />
    <li children={sig()} />
  </ul>
);
export function InComponent() {
  return <Comp><div title={sig()} textContent={sig()} /></Comp>;
}
