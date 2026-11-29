// Setup without semicolons before markup (synthetic statement ends).
export function View(props) @{
  const a = props.a
  let b = a + 1
  b++
  <div>{a}{b}</div>
}

export function Block() @{
  @{
    const x = 1
    const y = [x]
    <p>{y}</p>
  }
}
