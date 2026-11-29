// solid-fuzz finding (seed 0x2, iteration 5306): jsx/ssr-hydratable.
// A spread element whose markup thunk holds a nested root (`data-x={{ r: c ? <b /> : 0 }}`),
// in a module where an earlier sibling reads `this`: legacy writes the thunk with a block body,
// `() => { var _v$3; return _$ssrElementAttribute(…); }`, while the rebuild declares the
// hydration key as a parameter, `(_v$3) => _$ssrElementAttribute(…)`. Without the `this`
// sibling the two agree. The rebuild should declare the key as legacy does here, or refuse.
export const v = (
  <Other>
    {() => <li title={this.e} />}
    {() => <li {...props} data-x={{ r: props.c ? <b /> : 0 }} />}
  </Other>
);
