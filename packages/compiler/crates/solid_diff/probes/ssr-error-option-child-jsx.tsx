// An `<option>` without a `value` whose one child holds JSX: its text is its value, which the
// server reads again. A compile error in SSR (`solid/option-value-jsx`), in a nested root too.
export const c = <div>{<option>{x ? <b /> : "y"}</option>}</div>;
