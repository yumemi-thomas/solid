// Dynamic mode: roots routed by tag, components and fragments at the root lowered by the
// universal transform, and the statement positions its walk drives (inventory §8).
import { store } from "./s";

export function App() {
  const a = <mesh />;
  const b = <div class="x">{store.a}</div>;
  return (
    <>
      {a}
      {b}
      <group>{store.b}</group>
      <section>{store.c}</section>
    </>
  );
}
export const comp = (
  <Comp ref={store.r} a={<mesh />} b={<div />}>
    <span />
    <mesh />
  </Comp>
);
export class Field {
  dom = () => <div>{store.a}</div>;
  universal = () => <mesh>{store.b}</mesh>;
}
export const wrapped = <div /> as any,
  bare = <mesh />;
