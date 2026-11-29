// `@for` with an index, a key, both, `@empty`, nested loops and a destructured item.
export function List({ items }) @{
  <ul>
    @for (const item of items) {
      <li>{item.name}</li>
    }
  </ul>
}

export function Indexed({ items }) @{
  <ol>
    @for (const item of items; index i) {
      <li>{i()}: {item}</li>
    } @empty {
      <li>nothing</li>
    }
  </ol>
}

export function Keyed({ rows }) @{
  @for (const row of rows; key row.id) {
    <tr><td>{row.label}</td></tr>
  }
}

export function Both({ rows }) @{
  @for (const row of rows; index i; key row.id) {
    <tr data-index={i()}>{row.label}</tr>
  }
}

export function Nested({ grid }) @{
  <table>
    @for (const row of grid) {
      <tr>
        @for (const cell of row) {
          <td>{cell}</td>
        }
      </tr>
    }
  </table>
}

export function Destructured({ pairs }) @{
  @for (const { a, b } of pairs) {
    <span>{a}{b}</span>
  }
}
