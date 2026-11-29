// Parse error after a non-ASCII prefix (the UTF-16 route).
const é = "✓✓✓";
export function View() @{
  @if (é {
    <div />
  }
}
