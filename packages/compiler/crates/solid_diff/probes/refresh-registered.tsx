// Call-shaped component bindings (#3090): rendered as a JSX tag here, or asserted with a
// `@refresh component` comment.
import { styled, hoc, Base } from "./factory";
import { createContext } from "solid-js";

export const Tagged = styled.div`color: red;`;
export const Called = hoc(Base, { theme: Theme });
export const Constructed = new Factory(Called);
const NotRendered = hoc(Base);
const Member = hoc(Base);
var Twice = hoc(1);
var Twice = hoc(2);
const Theme = createContext("light");

// @refresh component
export const Leading = hoc(Tagged, Theme, Called, NotRendered, window.x);

const first = hoc(), /* @refresh component */ Second = hoc(first);
//@refresh component
const LineTight = hoc();
/** @refresh component */
const JsDoc = hoc();
/*@refresh component*/ const BlockTight = hoc();
const Trailing = hoc(); // @refresh component
const Wrapped = hoc(Base) as unknown as Component;
const Plain = 1;

export function View() {
  const Shadow = 1;
  return (
    <div>
      <Tagged />
      <Called>
        <Constructed />
      </Called>
      <Member.Item />
      <Twice />
      <Wrapped />
      {(() => {
        const NotRendered = () => null;
        return <NotRendered />;
      })()}
    </div>
  );
}
