// JSX in an `@if` test, an `@for` iterable, a key, a `@case` test, and code-block setup.
export function View({ list, pick, keyOf }) @{
  <>
    @if (pick(<i>test</i>)) {
      <p>shown</p>
    }
    @for (const item of list(<b>iterable</b>); key keyOf(item, <u>key</u>)) {
      <span>{item}</span>
    }
    @switch (pick(<s>subject</s>)) {
      @case pick(<em>case</em>): {
        <p>matched</p>
      }
    }
    @{
      const setup = <small>setup</small>;
      <div>{setup}</div>
    }
  </>
}
