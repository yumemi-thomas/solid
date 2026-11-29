import { store } from "./s";

// A hoisted root's setup is lowered at the end of its list, after the later statements' roots.
const a = <div>{store.a && <span>{store.x}</span>}</div>;
const b = <p onClick={() => <q>{store.y}</q>}>{store.b}</p>;
// In place, the setup is inside the arrow called at once: lowered with the statement.
export const c = [<div>{store.c && <i>{store.z}</i>}</div>, <b>{store.d}</b>];
// Several roots in one statement: each root first, then each one's nested roots.
call(<div title={store.e ? <u /> : 1} />, <Comp x={<s>{store.f}</s>} />);
// A nested root inside a nested root inside a nested root.
export function deep() {
  return (
    <div>
      {store.g && (
        <section>{store.h && <article>{store.i && <em>{store.j}</em>}</article>}</section>
      )}
    </div>
  );
}
// Declarators split before a root with setup; a root without setup does not split.
const d = store.k, e = <hr />, f = <div>{store.l && <mark />}</div>;
export { a, b, d, e, f };
