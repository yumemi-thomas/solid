// solid-fuzz finding (seed 0xa, iteration 105450): an `<option>` with two `value` attributes.
// Of several `value` (or `selected`) attributes the last one wins, as in the SSR markup.
export const o = <select><option value={h} value={1} /></select>;
// Under a selected `<select>`, the option's value is the last one (`_$ssrOption("1", _s$)`),
// and the `<select>`'s own value is its last one too (`_$ssrSelect("z")`).
export const p = <select value={v}><option value={h} value={1} /><option selected={s} selected={false} value="b" /></select>;
export const q = <select value={v} value="z"><option value="z" /></select>;
