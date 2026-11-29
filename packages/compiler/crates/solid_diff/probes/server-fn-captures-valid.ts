// Captures a server function may make: its own scope, module scope, globals, types.
import { db } from "./db";
const top = 1;
type Shape = { x: number };

function outer(param: number) {
  const local = 2;
  type LocalType = { y: number };
  return async (input: Shape, ...rest: unknown[]): Promise<LocalType | typeof local> => {
    "use server";
    const own = input.x + top;
    function nested(this: unknown) {
      return this ?? arguments.length;
    }
    class Inner {
      read() {
        return this;
      }
    }
    return { y: own + db.count + rest.length + Math.max(1) } as LocalType;
  };
}

const marked = function (this: unknown) {
  "use server";
  return [this, arguments.length];
};
