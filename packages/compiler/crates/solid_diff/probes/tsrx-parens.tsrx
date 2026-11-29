// Parenthesized tests and keys, with comments inside the parentheses.
export function View({ a, rows }) @{
  <div>
    @if (((a))) {
      <p>a</p>
    }
    @if ((/* why */ a && (rows.length))) {
      <p>both</p>
    }
    @for (const row of (rows); key ((row.id))) {
      <i>{(row.label)}</i>
    }
  </div>
}
