// The same with a root lowered in place beside it: its thunk took the setup, which now goes before the statement.
declare const x: any, foo: any;
declare function y(): any;
export function beside() {
  const a = <div>{x}</div>, b = foo(<div>{y()}</div>);
  return [a, b];
}
