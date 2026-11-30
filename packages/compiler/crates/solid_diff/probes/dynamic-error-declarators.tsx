// Dynamic mode: several errors in a declaration's bare roots; the first is reported (legacy's
// universal walk went on lowering the later ones).
export const a = <div classList={{ a: 1 }} />,
  b = <view><span /></view>;
