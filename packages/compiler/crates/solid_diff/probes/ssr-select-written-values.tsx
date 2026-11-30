// A bound `<select>`'s object value is written as it is (legacy folded its values in place:
// `{ a: 1 }`), and a function child under it renders in the select's state, its body the
// `_$ssrIn` thunk (as Babel writes it). The rebuild refused both.
const k = 1;
export const object = <select value={{ a: k }}><option value="x" /></select>;
export const callback = <select value={v}>{() => <option value="a" />}</select>;
export const text = <select value={v}><option>{() => label}</option></select>;
declare const v: string, label: string;
