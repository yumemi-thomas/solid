// A removed attribute after astral characters (two UTF-16 units, four bytes) on its line.
declare const f: () => void;
export const a = <p>😀😀 <b on:click={f} /></p>;
