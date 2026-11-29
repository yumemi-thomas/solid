// Under `requireImportSource` the gate returns the authored source, and still the stylesheet.
export function View() @{
  <>
    <style>.a { color: red }</style>
    <div class="a" />
  </>
}
