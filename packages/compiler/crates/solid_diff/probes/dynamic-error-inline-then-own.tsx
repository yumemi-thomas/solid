// Dynamic mode: an error in a root a universal element lowers inline is recorded, and the
// element's own later error replaces it; roots lowered inline after it are not lowered.
export const a = (
  <view s={<div classList={{ a: 1 }} />} t={<p classList={{ t: 1 }} />}>
    {<b classList={{ b: 1 }} />}
    <span />
  </view>
);
