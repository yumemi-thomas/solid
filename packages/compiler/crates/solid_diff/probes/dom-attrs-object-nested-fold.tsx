// A nested object whose values Babel folds in place.
const W = 1;
export const a = <div style={{ a: { b: W + 1 } }} />;
