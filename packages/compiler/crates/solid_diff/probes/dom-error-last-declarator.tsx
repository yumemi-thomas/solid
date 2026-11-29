// Legacy records an error and still lowers the declaration's later bare roots: the last error
// is the one reported (a wrapped one is not lowered, a statement after it neither).
export const a = <div classList={{ a: 1 }} />,
  b = <span />,
  c = <i classList={{ c: 1 }} /> as any,
  d = <b classList={{ d: 1 }} />;
export const e = <p classList={{ e: 1 }} />;
