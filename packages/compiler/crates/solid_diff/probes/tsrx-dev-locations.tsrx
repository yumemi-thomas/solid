// Dev locations of authored elements and components, and of the generated `Show` and `For`.
import { Comp } from "./comp";

export function View({ ready, items }) @{
  <main>
    <Comp a={1} />
    @if (ready) {
      <Comp a={2} />
    }
    @for (const item of items) {
      <p>{item}</p>
    }
  </main>
}
