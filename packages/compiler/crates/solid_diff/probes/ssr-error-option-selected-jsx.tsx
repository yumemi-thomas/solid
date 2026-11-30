// JSX as an `<option>`'s `selected`, outside a `<select>` (the option asks its owner's state):
// a compile error in SSR (`solid/option-value-jsx`).
export const b = <option selected={<b />} />;
