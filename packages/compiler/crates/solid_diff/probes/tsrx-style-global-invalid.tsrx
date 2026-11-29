// An invalid `:global` is the style engine's error.
export function View() @{
  <>
    <style>.a :global(.b) .c { color: red }</style>
    <div />
  </>
}
