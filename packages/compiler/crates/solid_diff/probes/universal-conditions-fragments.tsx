import { Show } from "solid-js";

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
export const ShowText = (props: { ready: boolean }) => (
  <view>
    <Show when={props.ready}>text</Show>
  </view>
);
export const ShowElement = (props: { ready: boolean }) => (
  <view>
    <Show when={props.ready}>
      <text>ready</text>
    </Show>
  </view>
);
