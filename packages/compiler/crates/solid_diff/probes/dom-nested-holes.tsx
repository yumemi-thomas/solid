import { store, list } from "./s";

export const a = (
  <div>
    {store.a ? <b>{store.b}</b> : <i>{store.c}</i>}
    {store.d && store.e && <u>{store.f}</u>}
    {store.g || <s />}
    {store.h ? (store.i ? <em /> : <strong>{store.j}</strong>) : null}
    {list.map((item) => <li>{item}</li>)}
    {list.map((item) => {
      const row = <tr>{item.a}</tr>;
      return <tbody>{row}</tbody>;
    })}
    {<span>{store.k}</span>}
    {<p />}
    {store.l(<q />)}
  </div>
);
export function b(props: { when: boolean }) {
  const view = <div>{props.when ? <a href="x">{store.m}</a> : <hr />}</div>;
  return <section>{view}{store.n && <nav>{store.o}</nav>}</section>;
}
