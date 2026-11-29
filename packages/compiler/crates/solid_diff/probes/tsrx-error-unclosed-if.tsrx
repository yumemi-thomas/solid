// Parse error: an unclosed `@if`.
export function View({ a }) @{
  @if (a) {
    <div />
}
