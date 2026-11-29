// A name assigned anywhere never folds: the child is dynamic, and the module falls back.
let changed = "before";
changed = "after";
export const reassigned = <p>{changed}</p>;
