// Dynamic mode: an error in a root a universal element lowers inline stops the walk and is
// reported (legacy recorded it and reported the element's own later error instead).
export const a = (
  <view s={<div classList={{ a: 1 }} />} t={<p classList={{ t: 1 }} />}>
    {<b classList={{ b: 1 }} />}
    <span />
  </view>
);
