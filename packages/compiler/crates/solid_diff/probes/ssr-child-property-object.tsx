// SSR writes a child property's object value (and a textarea's) with its confident values
// folded to literals, as it writes an attribute's. Found by fuzzing (seed 0x10, #49905).
declare const props: any;
const folded = "";
const count = 1;

export const value = <textarea value={{ folded }} />;
export const defaultValue = <textarea defaultValue={{ folded, count }} />;
export const text = <div textContent={{ folded: folded + count }} />;
export const nested = <p innerText={{ a: { folded } }} />;
export const html = <div innerHTML={{ folded, b: 1 }} />;
export const reactive = <div textContent={{ folded, s: props.s }} />;
export const spread = <div {...props} textContent={{ folded }} />;
