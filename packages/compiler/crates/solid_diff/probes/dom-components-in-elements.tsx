import { store, Inner } from "./c";

export const a = <div><Comp /></div>;
export const b = <div>a<Comp />b</div>;
export const c = <div><Comp /><Comp /></div>;
export const d = <div><span>x</span><Comp />{store.a}<b>y</b></div>;
export const e = <div><Comp ref={store.fn()} />text</div>;
export const f = <div><span /><Comp><p>{store.p}</p></Comp>{store.q}</div>;
export const g = <div><Inner><i class={store.i}>{store.j}</i></Inner><em>{store.k}</em></div>;
export const h = <ul><li><Comp /></li><li>{store.l}</li></ul>;
export const i = <div>{store.x}<Comp />{store.y}</div>;
