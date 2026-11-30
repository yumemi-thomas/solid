// solid-fuzz finding (seed 0x1, iteration 338; also 12566, 10856): jsx/ssr-hydratable.
// The same stolen setup as ssr-stolen-setup-attribute-arrow.tsx, with only the outer root's
// hydration key to steal: legacy declares `var _v$ = _$ssrHydrationKey()` inside the nested
// root's getter for `title`, so the outer `_$ssr(_tmpl$, _v$, …)` reads an undeclared `_v$`.
// The rebuild declares it in the function body, where the root reads it (step 16).
export function C(props) {
  return <section data-x={() => <h1 title={props.title} />} />;
}
