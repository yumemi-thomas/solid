// A root inside a call in one declarator fails, and a later declarator's bare root fails too:
// which error legacy reports.
declare function use(node: any): any;
export const c = use(<i classList={{ c: 1 }} />),
  d = <b classList={{ d: 1 }} />,
  e = <u />;
