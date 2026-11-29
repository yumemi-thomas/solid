// Parse error: an unterminated regular expression literal.
export function View() @{
  const r = /abc
  <div />
}
