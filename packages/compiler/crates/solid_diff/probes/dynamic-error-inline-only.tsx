// Dynamic mode: an error in a root a universal element lowers inline, with none of its own.
export const a = (
  <view s={<div classList={{ a: 1 }} />}>
    {<b classList={{ b: 1 }} />}
    <Comp>
      <group />
    </Comp>
  </view>
);
