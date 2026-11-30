// A member tag whose object has a dash is a compile error in every mode; legacy wrote
// `_$createComponent(icons-.arrow, {})`, which does not parse.
export const a = <icons-.arrow />;
