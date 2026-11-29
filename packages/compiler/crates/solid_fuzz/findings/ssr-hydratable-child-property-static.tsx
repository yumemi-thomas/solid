// solid-fuzz finding (seed 0x5eed, iterations 46, 305; seed 0x1, iterations 1364, 2132, 12414,
// 12418, 12428, 12452, 13112, 13144): jsx/ssr-hydratable (and its source-map task).
// A child property whose value is static (`textContent={undefined}`, `{null}`, a const) next to
// a dynamic attribute: legacy folds `value || " "` into the template (`"> </button>"`, and with
// `<html>` that folded text then trips the validator), while the rebuild emits an
// `_$ssrGroup(() => [attribute, _$escape(undefined || " ")], 2)`. The rebuild should fold the
// static value as legacy does, or refuse.
export const a = props => <button title={props.x} textContent={undefined} />;
export const b = () => <pre class="c" textContent={null} ref={props.r} />;
