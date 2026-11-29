// A block style with used, unused and element selectors; a `class` string, a `class`
// expression, a bare `class`, no `class`, a component and a dynamic tag.
export function View({ value, Tag }) @{
  <>
    <style>.used { color: red } .unused { color: blue } span { color: green } .other { margin: 0 }</style>
    <div class="used" />
    <span class={value} />
    <p class />
    <em />
    <Tag><i class="used other" /></Tag>
    <{Tag} />
  </>
}
