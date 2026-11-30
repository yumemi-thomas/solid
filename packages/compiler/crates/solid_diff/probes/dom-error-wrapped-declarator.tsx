// solid-fuzz finding (seed 0xbeef): the error of a root under a TypeScript wrapper in a
// declaration, before later bare roots that fail too: the first error is reported (legacy
// went on lowering the later roots and reported the last one).
export const a = <div />,
  c = <i classList={{ c: 1 }} /> as any,
  d = <b classList={{ d: 1 }} />;
