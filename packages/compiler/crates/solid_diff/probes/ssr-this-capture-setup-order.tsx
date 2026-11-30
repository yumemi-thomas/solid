// solid-fuzz finding (seed 0xbeef): the `this` capture's arrow around a module-level root takes
// its setup, which legacy's deferred walk walks as it meets it: a root lowered there has its
// output walked at once, so the `<b>` in its attribute is lowered before the `<select>` after it.
export const v = <details>{<a e={e ? <b /> : this.e}></a> & <select></select>}</details>;
export const w = (
  <section title={this.t}>
    {<i>{<em>{x}</em>}</i>}
    {<a e={<u />}></a> && <hr />}
  </section>
);
