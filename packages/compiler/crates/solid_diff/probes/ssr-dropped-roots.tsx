// The server drops event handlers and `prop:` values with the JSX in them: legacy never lowers
// those roots (the DOM writes them). A root its parent's output still holds is lowered as usual.
import { store } from "./s";
declare function mount(node: any): void;
export const handler = <button onClick={() => mount(<div>content {store.a}</div>)}>go</button>;
export const nested = (
  <section onInput={(e) => mount(<p>{store.b && <i>{store.c}</i>}</p>)}>
    <b onDblClick={() => <u />}>{store.d && <em>{store.e}</em>}</b>
  </section>
);
export const property = <input prop:value={<span>{store.f}</span>} />;
export const component = <Comp header={<h1>{store.g}</h1>} onClose={() => <dialog />} />;
export function F(props) {
  const local = <a onClick={[props.f, <i />]}>{props.x}</a>;
  return <div onMouseDown={() => this.t(<hr />)}>{local}</div>;
}
