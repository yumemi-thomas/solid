// Semantic error: a `return` that escapes a template block.
export function View({ a }) @{
  <div>
    @if (a) {
      return;
    }
  </div>
}
