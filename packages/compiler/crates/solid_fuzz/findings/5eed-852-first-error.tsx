// solid-fuzz seed 0x5eed, iteration 852: two roots with errors; the first in source order (the
// <Show> callback's body, nested in the consequent) is reported, legacy reported the alternate's.
// An intended difference: docs/batch-5-numbering-design.md §5.2(c).
const x = 1, label = "l", item = 2;
const [count, setCount] = createSignal(0);
const For = (p) => p.children;
export const v0 = props.ok ? <Show when={count()}>{(v) => <textarea data-x="1" class={["a", { b: props.b }]}>héllo&#123;&amp;<span for="x" textContent={() => count() + 1}>--<summary onInput={fn} aria-label={`t${x}`} class="a b"></summary><slot draggable onClick={() => setCount(count() + 1)} title="q&quot;uoéte's"></slot>
  <script ref={(e) => fn(e)} $key={item}></script></span></textarea>}</Show> : <Other b={/*@static*/ props.a} on:click={fn} a="s"><g onClick={() => setCount(count() + 1)} selected>
  <label data-x="1" class="a b" title="q&quot;uoéte's">
  {undefined}</label>$x-- </g><li onClick={[fn, item]}>{this.name && <br draggable class={{ a: 1 } ? <b /> : count() + 1} />}<math class="a b">
  &#123;hello
    
  <Dynamic component={props.as} a={1}></Dynamic>{count()}</math>{fn()}<slot>
    
    héllo{/* comment */}</slot></li>\n  </Other>;
