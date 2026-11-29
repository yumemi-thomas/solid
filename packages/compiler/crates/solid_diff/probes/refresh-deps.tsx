import { Imported, type TypeOnly } from "./components";
import type { AlsoType } from "./types";
import * as ns from "./ns";

let count = 0;
const local = 1;
const Sibling = () => <div />;

export const App = (props: { n: number } = defaults) => {
  count = 1;
  count += local;
  [count] = pair;
  ({ count } = obj);
  obj.prop = count;
  const shadow = Imported;
  const value = (window.outer as Value<typeof local>) satisfies Shape;
  const arrow = <T,>(x: T): T => x;
  return (
    <div>
      <Imported />
      <TypeOnly />
      <AlsoType />
      <Sibling />
      <ns.Item.Nested />
      <this.thing />
      <Missing />
      {count}
      {undefined}
      {NaN}
      {value}
    </div>
  );
};

export function Other(this: Window, props) {
  function Imported() {
    return null;
  }
  return <Imported>{props.x}{globalThis.y}{local}</Imported>;
}
