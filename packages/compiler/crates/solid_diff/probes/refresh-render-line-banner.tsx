// A line comment at offset 0: the signature of a component whose render calls are fixed is
// printed from the rewritten body, where generated nodes have empty spans.
import { render, hydrate } from "@solidjs/web";
import * as web from "@solidjs/web";

export function App() {
  render(() => 1, document.body); // trailing
  if (ready) render(() => 2, el);
  else hydrate(() => 3, el);
  {
    web.render(() => 4, el);
  }
  for (;;) render(() => 5, el);
  for (const x in y) render(() => 6, el);
  for (const x of y) render(() => 7, el);
  while (busy) render(() => 8, el);
  do render(() => 9, el); while (busy);
  outer: render(() => 10, el);
  try {
    render(() => 11, el);
  } catch {
    render(() => 12, el);
  } finally {
    render(() => 13, el);
  }
  switch (mode) {
    case 1:
      render(() => 14, el);
    default:
      render(() => 15, el);
  }
  function nested() {
    render(() => 16, el);
  }
  const later = () => render(() => 17, el);
  (render as any)(() => 18, el);
  render!(() => 19, el);
  return <div />;
}

export default function Page() {
  hydrate(() => 20, el);
  return <main />;
}

function Plain() {
  render(() => 21, el);
  return <p />;
}

render(() => 22, el);
