// Dynamic mode: tags are compared exactly, namespaced ones as written.
import { store } from "./s";

export const svg = (
  <svg>
    <path d={store.d} />
    <rect />
  </svg>
);
export const namespaced = <a:b x={store.x} />;
export const custom = <my-element>{store.y}</my-element>;
