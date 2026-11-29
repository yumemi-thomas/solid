// A conditional child whose branch is a fragment of static text: legacy's universal transform
// lowers the branch before it classifies the condition (inventory §7).
export const Text = (props: { ready: boolean }) => (
  <view>{props.ready ? <>Loading</> : null}</view>
);
export const Empty = (props: { ready: boolean }) => <view>{props.ready ? <></> : null}</view>;
export const Two = (props: { ready: boolean }) => (
  <view>{props.ready ? <>a{"b"}</> : "c"}</view>
);
export const Dynamic = (props: { ready: boolean; n: number }) => (
  <view>{props.ready ? <>{props.n}</> : null}</view>
);
export const Logical = (props: { ready: boolean }) => <view>{props.ready && <>Ready</>}</view>;
export const Element = (props: { ready: boolean }) => (
  <view>{props.ready ? <text>Ready</text> : null}</view>
);
export const Marked = (props: { ready: boolean }) => (
  <view>{props.ready ? /*@static*/ <>a{"b"}</> : null}</view>
);
export const Spread = (props: { ready: boolean; list: string[] }) => (
  <view>{props.ready ? <>{...props.list}</> : null}</view>
);
export const Called = (props: { ready: boolean; read: () => string }) => (
  <view>{props.ready ? <>{props.read()}</> : null}</view>
);
export const Plain = (props: { ready: boolean }) => <view>{props.ready ? <>{read()}</> : null}</view>;
