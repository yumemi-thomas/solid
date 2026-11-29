// `/*@static*/` on a child, on an attribute, and in an `@if` test.
export function View(props) @{
  <div title={/*@static*/ props.title}>
    {/*@static*/ props.x}
    @if (/*@static*/ props.ready) {
      <span>{props.y}</span>
    }
  </div>
}
