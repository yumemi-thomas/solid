// An imported `Show` captures the generated tag of `@if`.
import { Show } from "./mine";

export function View({ ready }) @{
  @if (ready) {
    <p>ready</p>
  } @else {
    <p>not ready</p>
  }
}

export const Other = () => <Show when={true}>authored</Show>;
