// Dynamic mode: the element's own error is reported, its root coming first in source order
// (legacy too; until batch 5 the rebuild lowered the nested roots inline and reported theirs).
export const a = (
  <view s={<div classList={{ a: 1 }} />} t={<p classList={{ t: 1 }} />}>
    {<b classList={{ b: 1 }} />}
    <span />
  </view>
);
