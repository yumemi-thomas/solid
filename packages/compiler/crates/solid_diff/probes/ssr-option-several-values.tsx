// solid-fuzz finding (seed 0xa, iteration 105450): an `<option>` with two `value` attributes:
// legacy reads one as written and another as its value. Refused.
export const o = <select><option value={h} value={1} /></select>;
