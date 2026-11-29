// Dynamic tags and shorthand attributes.
export function View({ as, value, Input }) @{
  <>
    <{as} class="x" id={value}>child</{as}>
    <{as} />
    <Input {value} />
    <input {value} />
  </>
}
