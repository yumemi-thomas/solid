// A component ref that is an optional call is an optional chain Babel dropped too: a compile
// error (`solid/ref-optional-target`), in a nested root as well.
import { holder } from "./r";

export const a = <div>{<Comp ref={holder.get?.()} />}</div>;
