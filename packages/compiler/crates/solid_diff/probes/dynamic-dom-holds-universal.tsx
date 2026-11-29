// Dynamic mode: universal elements inside DOM subtrees are left raw for the deferred walk, a
// component's or fragment's element child included, so they are numbered after the DOM root
// (inventory §8).
import { store } from "./s";

export const inComponent = (
  <div>
    <Comp>
      <mesh scale={store.s} />
      <span>{store.a}</span>
      <light />
    </Comp>
    <p>{store.b}</p>
  </div>
);
export const inHole = <div>{store.on ? <mesh /> : <span />}</div>;
export const inAttribute = <div title={store.t} data-el={<mesh />} />;
export const inFragmentChild = (
  <div>
    <Comp>
      <>
        <mesh />
        <span />
      </>
    </Comp>
  </div>
);
export const nested = (
  <div>
    <Comp>
      <group>
        <Inner>
          <span>{store.c}</span>
          <mesh />
        </Inner>
      </group>
    </Comp>
  </div>
);
