// A component ref whose optional member is not on an identifier (`a.b?.c`) has no assignment,
// and Babel dropped the prop: a compile error (`solid/ref-optional-target`), through `!`.
import { holder } from "./r";

export const a = <Comp ref={holder.nested?.el!} />;
