// A fragment deeper inside a condition branch: its lowered value, read with no marker.
export const Nested = (props: { ready: boolean; more: boolean }) => (
  <view>{props.ready ? (props.more ? <>x</> : null) : null}</view>
);
export const Array = (props: { ready: boolean }) => <view>{props.ready ? [<>x</>] : null}</view>;
