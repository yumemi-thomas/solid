// A bound `<select value>` reads its value once into `_s$ = _$ssrSelect(value)` and writes no
// `value` attribute; every hole of its template renders under that state (`_$ssrIn`, a thunk
// staying one), and each `<option>` asks `_$ssrOption(value, select, own)` whether it is
// selected: its value is its `value` attribute (copied) or its text. An unbound select's options
// get no hole; an option outside a select asks its owner.
declare const value: string, rows: string[], label: string;
declare function sig(): any;
declare const Comp: any;
const folded = "b";
export const bound = (
  <select value="a&amp;b" class={sig()}>
    <option value="a">A</option>
    <option value={folded}>B</option>
    <option value={sig()} selected>C</option>
    <option selected={sig()}>  Text   with &amp; space </option>
    <option selected={false}>{label}</option>
    <option>{"x"} y</option>
    <option><b>markup</b></option>
    <optgroup label="g">
      <option value={value} />
    </optgroup>
    {rows.map((row) => row)}
    {sig()}
    <Comp />
    <span {...rows}>{sig()}</span>
  </select>
);
export const dynamic = (
  <select value={sig()}>
    <option value="a" />
    {sig() ? "a" : label}
  </select>
);
export const foldedValue = <select value={folded}><option>b</option></select>;
export const bare = <select value><option>v</option></select>;
export const unbound = <select name="u"><option value="a">a</option></select>;
export const outside = <datalist><option value="a" /><option>{sig()}</option></datalist>;
export const siblings = (
  <form>
    <select value={value}><option>outer</option></select>
    <select value="inner"><option>inner</option>{sig()}</select>
    <option>after</option>
  </form>
);
export const content = <select value={value}><option textContent={label} /></select>;
