// Dynamic mode: the universal transform's walk lowers a declaration's later bare roots after
// an error too.
export const a = <div classList={{ a: 1 }} />,
  b = <view><span /></view>;
