// solid-fuzz finding (seed 0x5eed, iterations 694, 706, 1933; seed 0x1, 7100, 11008): every SSR task.
// A root whose attribute is an arrow returning JSX with a hole (`<slot>{props.a}</slot>`):
// legacy declares the outer root's later setup (`_v$`, the `title={<i />}` getter of `<a>`)
// inside the nested root's hole closure, so `_v$` is out of scope where the outer `_$ssr` reads
// it. The rebuild declares `_v$` in the function body (correct JavaScript, different bytes); it
// should refuse this shape as a stolen setup instead.
export function C(props) {
  return (
    <div title={() => <slot>{props.a}</slot>}>
      <a title={<i />} />
    </div>
  );
}
