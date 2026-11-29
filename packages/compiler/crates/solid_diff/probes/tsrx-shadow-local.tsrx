// A local `For` in one function; generated `Show`, `Switch` and `For` in another. Legacy keys
// built-in shadowing by span start, so one shadowed generated tag shadows all of them.
export function A(props) @{
  const For = props.list;
  <div>{For}</div>
}

export function B({ ready, mode, items }) @{
  <section>
    @if (ready) {
      <p>ready</p>
    }
    @switch (mode) {
      @case 1: {
        <b>one</b>
      }
      @default: {
        <i>other</i>
      }
    }
    @for (const item of items) {
      <span>{item}</span>
    }
  </section>
}
