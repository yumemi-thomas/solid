import { store, items } from "./s";

export function A() {
  return (
    <ul>
      <For each={items}>
        {(item) => (
          <li onClick={() => <b>{item.a}</b>}>
            {item.name}
            {item.open && <ol>{item.children.map((child) => <li>{child}</li>)}</ol>}
          </li>
        )}
      </For>
      <Index each={items}>{(item) => {
        if (item().hidden) return <hr />;
        const label = <span>{item().label}</span>;
        return <p>{label}</p>;
      }}</Index>
    </ul>
  );
}
export const B = () => <div>{store.a(function () { return <section>{store.b}</section>; })}</div>;
export const C = () => {
  const handlers = { x: () => <i /> };
  return <div>{handlers.x()}{[1, 2].map((n) => <b>{n}</b>)}</div>;
};
