// JSX in a declaration pattern beside a JSX initializer (batch 5, C5a): a default is a root of
// its own, laid out in source order and evaluated in place, only when its value is undefined.
import { store } from "./s";

export const { first = <b>{store.a}</b>, second = <i /> } = store.p,
  view = <p>{store.b}</p>;
export const [head = <u>{store.c}</u>] = store.items,
  tail = <s>{store.d}</s>;
