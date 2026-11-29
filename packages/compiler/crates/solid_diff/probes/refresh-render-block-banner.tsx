/* banner */ import { render } from "@solidjs/web";

export function Mount(props) {
  render(() => props.view, document.getElementById("root"));
  return null;
}

if (import.meta.env.DEV) render(() => <Mount />, root);
