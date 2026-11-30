// The optional refs that compile: a component's `a?.b` keeps Babel's `!!a && (a.b = r$)`, and
// so does `a?.b!` (legacy dropped it: oxc keeps the `!` in the chain, Babel outside it). A
// native element applies any optional chain when it is callable, with no assignment.
import { holder, k } from "./r";

export const a = <Comp ref={holder?.el} />;
export const b = <Comp ref={holder?.el!} />;
export const c = <div ref={holder?.[k]} />;
export const d = <div ref={holder.nested?.el} />;
export const e = <div ref={holder?.a.b} />;
export const f = <div ref={holder.get?.()} />;
