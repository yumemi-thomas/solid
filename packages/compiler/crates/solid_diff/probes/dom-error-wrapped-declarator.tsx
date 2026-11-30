// solid-fuzz finding (seed 0xbeef): legacy records the error of a root under a TypeScript
// wrapper in a declaration and still lowers the declaration's later bare roots: the last error
// is the one reported.
export const a = <div />,
  c = <i classList={{ c: 1 }} /> as any,
  d = <b classList={{ d: 1 }} />;
