import { Show } from "solid-js";

// A lowered `<Show>` whose body is a fragment of static text, inside a native element: legacy's
// universal transform lowers the body before it classifies the ternary (inventory §7 kind 3).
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
