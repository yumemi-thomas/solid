// solid-fuzz findings (seed 0x3, iteration 10246; seed 0x4, iteration 8526): every SSR task.
// An attribute written in place because a static marker precedes it, holding JSX: the nested
// root lowered there (its attribute thunk, or an arrow called in place) takes the outer root's
// later setup (`_v$ = _$escape(Comp(…))`, `_ref$ = l`). Refused as a stolen setup.
export function C() {
  return (
    <section s={/*@static*/ s ? <p L={p.l} /> : null}>
      <Comp k={n} />
    </section>
  );
}
export function D() {
  return <s l={/*@static*/ p & <section>{(() => <b />)()}</section>} ref={l} />;
}
