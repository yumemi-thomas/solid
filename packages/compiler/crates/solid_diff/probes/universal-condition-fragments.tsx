// A condition test holding a fragment is as reactive as the value the fragment lowers to. Without
// a memo helper, a fragment child holding JSX is a thunk, and a zero-argument call's callee is
// read as it is. The rebuild refused these; it now writes legacy's output.
export const test = <div>{<>{x()}</> ? a() : b()}</div>;
export const jsx = <div>{c() ? <>{f(<i />)}</> : null}</div>;
export const callee = <div>{c() ? <>{(a ? b : d)()}</> : null}</div>;
export const sequence = <div>{c() ? <>{(0, f)()}</> : null}</div>;
declare const x: () => any, a: any, b: any, c: () => boolean, d: any, f: (...args: any[]) => any;
