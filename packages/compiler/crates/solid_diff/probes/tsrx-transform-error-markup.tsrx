// Invalid markup (the validator) under `@if`.
export function View({ ready }) @{
  @if (ready) {
    <table><tr><td>cell</td></tr></table>
  }
}
