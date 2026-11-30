// An element or fragment asked about directly (a hole's value, an attribute's) reads its
// children as legacy sees them after `lowerShow`: a `<Show>` child lowered in place is
// `{when ? <>children</> : fallback}`, reactive when `when` or `fallback` is, so the hole
// becomes a thunk. Found by fuzzing (seed 0x3, #44385).
declare const s: { n: number; m: number; f: string };
declare const a: boolean;

export const fragment = <div>{<><g /><Show when={s.n}>x</Show></>}</div>;
export const element = <div>{<span><Show when={s.n}>x</Show></span>}</div>;
export const two = <div>{<><Show when={a}>x</Show><Show when={s.m}>y</Show></>}</div>;
export const fallback = <div>{<><Show when={a} fallback={s.f} /></>}</div>;
export const attribute = <div title={<><Show when={s.n}>x</Show></>} />;
export const still = <div>{<><Show when={a}>x</Show></>}</div>;
