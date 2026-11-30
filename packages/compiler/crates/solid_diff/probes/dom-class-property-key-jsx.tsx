// JSX in a class property's computed key and decorator (batch 5, C5b): roots of their own, laid
// out in source order before the property's value, and evaluated when the class is defined.
import { store } from "./s";
declare const mark: (node: unknown) => (target: unknown, key: string) => void;
declare const name: (node: unknown) => string;

export class Keys {
  [name(<b>{store.a}</b>)] = <i>{store.b}</i>;
  @mark(<u>{store.c}</u>) decorated = <s />;
}
