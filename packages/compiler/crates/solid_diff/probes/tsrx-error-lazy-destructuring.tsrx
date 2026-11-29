// Authored lazy destructuring is refused.
export function View(&{ a, b }) @{
  <div>{a}{b}</div>
}
