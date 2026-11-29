// Universal attributes are props as written (inventory §3): nothing normalized, merged or
// dropped, the removed 1.x forms and `_hk` included.
import { store } from "./s";

const label = "fixed";
const n = 2;
export const asWritten = (
  <view
    class="a"
    className="b"
    class="c"
    style={{ color: "red", width: n }}
    textContent="t"
    innerHTML="<b>x</b>"
    prop:htmlFor="f"
    $key="k"
    _hk="h"
    xmlns="urn:x"
    on:click={() => {}}
    classList={{ a: true }}
    use:tooltip
    bare
    entity="a&amp;b&quot;"
    folded={label + "/p"}
    number={-1}
    literal={"lit"}
    template={`t${n}`}
    marked={/*@static*/ store.id}
    onClick={() => store.go()}
    onMember={store.handler}
    data-x={[1, 2]}
  />
);
export const textarea = <textarea value="v" defaultValue={label} />;
export const empty = <view a={} b="x" />;
export const objectFold = <view config={{ size: n, nested: { label } }} />;
