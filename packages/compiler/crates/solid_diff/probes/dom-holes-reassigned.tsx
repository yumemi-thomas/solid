// A name assigned anywhere never folds: the child is inserted as a hole.
let changed = "before";
changed = "after";
export const reassigned = <p>{changed}</p>;
