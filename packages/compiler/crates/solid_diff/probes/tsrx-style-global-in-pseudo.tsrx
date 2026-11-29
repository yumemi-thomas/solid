// A bare `:global` inside `:global(...)` is the style engine's error.
export function View() @{
  <>
    <style>:global(.x:global) { color: red }</style>
    <div class="a" />
  </>
}
