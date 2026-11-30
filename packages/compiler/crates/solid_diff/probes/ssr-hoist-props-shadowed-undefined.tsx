// solid-fuzz finding (seed 0x2): a spread element's call writes `undefined`, the global, which
// `hoistProps` never takes for a binding of that name (legacy kept the literal, in its TDZ).
function T() {
  const undefined = (() => {})(
    <Show n={d()}>
      <li {...s} />
    </Show>
  );
}
