// Several compile errors in one declaration: the first in lowering order is reported (legacy
// went on lowering the later bare roots and reported the last one).
export const a = <div classList={{ a: 1 }} />,
  b = <span />,
  c = <i classList={{ c: 1 }} /> as any,
  d = <b classList={{ d: 1 }} />;
export const e = <p classList={{ e: 1 }} />;
