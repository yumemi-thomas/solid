// A removed 1.x attribute under `@if`: legacy reports `(1:1)` without a source map, and the
// real position with one.
export function View({ ready, on }) @{
  @if (ready) {
    <div classList={{ on }} />
  }
}
