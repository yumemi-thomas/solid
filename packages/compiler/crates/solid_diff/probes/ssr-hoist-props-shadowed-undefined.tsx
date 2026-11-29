// solid-fuzz finding (seed 0x2): a spread element's call writes `undefined`, which `hoistProps`
// reads as whatever binding of that name is in scope (refused).
function T() {
  const undefined = (() => {})(
    <Show n={d()}>
      <li {...s} />
    </Show>
  );
}
