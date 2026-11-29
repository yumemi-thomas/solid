// Styles owned by control flow, and the `@for` and `@pending` boundaries.
const Component = props => props.children;

export const Owned = ({ visible, items, Tag }) => <>
  <style>span { color: red } i { color: blue }</style>
  @if (visible) { <span /> }
  @for (const item of items) { <i /> }
  <{Tag} />
  <Component><strong /></Component>
</>;

export const Boundaries = ({ items }) => <>
  <style>.outer { color: red }</style>
  @for (const item of items) { <><style>.loop { color: blue }</style><b /></> }
  @try { <u /> } @pending { <><style>.pending { color: green }</style><em /></> }
</>;

export const ForOnly = ({ items }) => @for (const item of items) { <><style>.loop { color: red }</style><b class="loop" /></> };

export function InBlock() @{
  <>
    <style>.block { color: red }</style>
    <div class="block" />
  </>
}
