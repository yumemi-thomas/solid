// A style `ref` in every form: direct, member, callback, call, array and `{ current }`.
let styles;
const holder = {};
const callback = value => value;
const getRef = () => ({ current: null });

export function Direct() @{
  let local;
  <>
    <style ref={local}>.foo { color: red }</style>
    <div class="foo" />
  </>
}

export const forms = <>
  <style ref={[styles, holder.value, value => callback(value), { current: null }, getRef()]}>.foo { color: red } div { color: blue }</style>
  <div />
</>;

export const member = <>
  <style ref={holder.other}>.bar { color: red }</style>
  <b class="bar" />
</>;

export const call = <>
  <style ref={getRef()}>.baz { color: red }</style>
  <i class="baz" />
</>;
