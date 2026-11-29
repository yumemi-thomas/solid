// A destructured `@for` item together with `key`.
export function View({ rows }) @{
  @for (const { id } of rows; key id) {
    <div>{id}</div>
  }
}
