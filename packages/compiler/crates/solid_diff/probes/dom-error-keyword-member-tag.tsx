// A member tag whose object is a reserved word is a compile error in every mode; legacy wrote
// `_$createComponent(class.v, {})`, which does not parse. It is reported before the `classList`
// error on <div>: it is syntactic, like a parse error.
export const a = <class.v label="x" />;
export const b = <div classList={{ b: 1 }} />;
