// A root inside a call in one declarator fails, and a later declarator's bare root fails too:
// the first error is reported (legacy reported the later one).
declare function use(node: any): any;
export const c = use(<i classList={{ c: 1 }} />),
  d = <b classList={{ d: 1 }} />,
  e = <u />;
