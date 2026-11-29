// Invalid markup in a `<Show>` child and its fallback.
import { Show } from "solid-js";
export const a = (props: { x: boolean }) => (
  <Show when={props.x} fallback={<span>fine</span>}>
    <table><tr><td>cell</td></tr></table>
  </Show>
);
