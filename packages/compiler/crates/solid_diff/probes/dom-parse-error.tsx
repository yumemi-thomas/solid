// A module the parser rejects: the first error is the compile error, in every mode.
export const a = <div>{(x, y)}</div>;
export const b = <module.a-b />;
export const c = <p></span>;
