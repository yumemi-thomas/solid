// JSX in a class property arrow's parameters (batch 5, C5c): the default is a root of its own,
// laid out in source order before the arrow's body, and evaluated per call.
import { store } from "./s";

export class Arrows {
  label = "k";
  render = (fallback = <em>{this.label}</em>) => <section>{fallback}{store.a}</section>;
}
