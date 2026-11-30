// Coverage pragmas legacy moves onto `children` getters: where a run goes (the parent's getter,
// a nested component's, or nowhere), decided on syntax alone before lowering.
import * as ns from "./ns";
import { Show } from "solid-js";
declare const state: any;
declare function Comp(props: any): any;
declare function Child(props: any): any;
// In a native element: anchored, printed nowhere.
export const native = (
  <div>
    {/* c8 ignore next */}
    <Comp>{state.a}</Comp>
  </div>
);
// Before a nested component whose only child is a namespace member: legacy's estimate counts it
// dynamic (a getter), whatever the facts say.
export const namespaceChild = (
  <Comp>
    {/* istanbul ignore next */}
    <Child>{ns.value}</Child>
  </Comp>
);
// A static child marked: no getter on the nested component, so the parent's takes it.
export const markedChild = (
  <Comp>
    {/* istanbul ignore next */}
    <Child>{/*@static*/ state.b}</Child>
  </Comp>
);
// Inside a lowered <Show> body and a function child.
export const show = (
  <Show when={state.on} fallback={<i />}>
    {/* c8 ignore next */}
    <Comp>{state.c}</Comp>
  </Show>
);
export const fn = <Comp>{() => <Child>{/* c8 ignore next */}{state.d}</Child>}</Comp>;
// Several runs: only the first leads.
export const runs = (
  <Comp>
    {/* c8 ignore next */}
    <b />
    {/* istanbul ignore next */}
    <i />
  </Comp>
);
// A getter component inside a component prop, with its own pragma.
export const prop = <Comp a={<Child>{/* c8 ignore next */}{state.e()}</Child>} />;
// Statement roots and a class method.
export function F(props: any) {
  const x = (
    <Comp>
      {/* c8 ignore next */}
      {props.value}
    </Comp>
  );
  return <section>{x}</section>;
}
export class K {
  render() {
    return (
      <Comp>
        {/* c8 ignore next */}
        {this.v}
      </Comp>
    );
  }
}
