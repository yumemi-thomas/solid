// Semantic error: a `break` that escapes `@for`.
export function View({ items }) @{
  <ul>
    @for (const item of items) {
      break;
    }
  </ul>
}
