import { store } from "./s";

// Class property roots lower on their own; their nested roots wait for the class statement.
export class K {
  field = <div>{store.a && <b>{store.b}</b>}</div>;
  arrow = () => <section onClick={() => <i />}>{store.c && <u>{store.d}</u>}</section>;
  component = <Comp render={<p>{store.e}</p>} />;
}
export const after = <main>{store.f && <aside />}</main>;
