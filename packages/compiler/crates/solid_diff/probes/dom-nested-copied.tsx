import { store } from "./s";

// `a && b` with JSX in `a` is not memoized (`_c$() ? b : a` would build `a`'s JSX twice).
export const a = <div>{store.f(<i />) && <b>{store.x}</b>}</div>;
