import { store } from "./s";

export const a = (
  <div
    onClick={() => <i>{store.a}</i>}
    onMouseDown={[store.handler, <b />]}
    onFocus={[() => <u />, store.data]}
    onScroll={() => <s>{store.b}</s>}
    onCustom={store.custom(<em />)}
    title={store.c ? <span /> : "x"}
    data-x={(() => <p>{store.d}</p>)()}
  >
    <input value={store.e(<q />)} onInput={() => <hr />} />
    {store.f}
  </div>
);
export const b = <div class={store.g(<mark />)} style={store.h} />;
