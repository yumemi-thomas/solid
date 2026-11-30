// A component ref whose chain goes on past its optional member (`a?.b.c`) has no assignment,
// and Babel dropped the prop: a compile error (`solid/ref-optional-target`), through `as`. It
// was `o` in dom-components-refs.tsx.
import { holder } from "./r";

export const a = <Comp ref={holder?.a.b as any} />;
