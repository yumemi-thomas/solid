// A component ref that is an optional computed member has no assignment, and Babel dropped the
// prop without a word: it is a compile error in every mode (`solid/ref-optional-target`).
import { holder, k } from "./r";

export const a = <Comp ref={holder?.[k]} />;
