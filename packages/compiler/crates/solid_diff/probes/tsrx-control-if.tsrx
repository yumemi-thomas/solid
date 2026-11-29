// `@if` alone, with `@else`, and as a chain; nested in markup.
export function One({ ready }) @{
  @if (ready) {
    <p>ready</p>
  }
}

export function Two({ ready }) @{
  @if (ready()) {
    <p>ready</p>
  } @else {
    <p>waiting</p>
  }
}

export function Chain({ n }) @{
  <div>
    @if (n() > 10) {
      <b>big</b>
    } @else if (n() > 5) {
      <i>medium</i>
    } @else if (n() > 0) {
      <u>small</u>
    } @else {
      <s>none</s>
    }
  </div>
}

export const inline = ({ a, b }) => @if (a) { @if (b) { <em>both</em> } @else { <em>a</em> } };
