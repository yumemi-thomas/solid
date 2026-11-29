import { store } from "./s";

// `a && b` reads `a` twice: JSX in it would be lowered twice.
export const a = <div>{store.f(<i />) && <b>{store.x}</b>}</div>;
