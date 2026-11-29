// A fuzz finding on universal output: a static attribute before a spread folds before legacy
// walks it, so the JSX it held is never lowered (refused, as in the DOM).
import { store } from "./s";

export const folded = <view l={0 && <b />} {...store.p} />;
