// A removed 1.x attribute is an error at the first native root that holds it, in document
// order over that root's native subtree; components and earlier roots are untouched.
declare const Comp: any, f: () => void, x: boolean;
export const ok = <Comp classList={{ a: x }} on:click={f} use:tip attr:x="1" />;
export const fine = (
  <div>
    <Comp bool:hidden={x} />
  </div>
);
export const bad = (
  <div>
    <span title="t">
      <i on:click={f} classList={{ a: x }} />
    </span>
    <b attr:x="1" />
  </div>
);
export const later = <p use:tip />;
