// A textarea's bare or boolean default value is a `{true}` child legacy inserts as a hole:
// refused before analysis in the DOM.
export const bare = <textarea value />;
export const flag = <textarea defaultValue={false} />;
