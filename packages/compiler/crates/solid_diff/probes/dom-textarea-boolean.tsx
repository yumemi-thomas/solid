// A textarea's bare or boolean default value is a boolean child, which renders nothing: the
// textarea is empty, with no hole (legacy inserted `{true}` as one).
export const bare = <textarea value />;
export const flag = <textarea defaultValue={false} />;
