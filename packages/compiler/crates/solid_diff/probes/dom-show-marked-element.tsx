// A static marker before a `<Show>` keeps the component: the lowered ternary would read `when`
// once, where the component keeps reading it. Legacy lowered it and marked the ternary.
export const marked = /*@static*/ <Show when={a()}>x</Show>;
export const inner = <div>{/*@static*/ <Show when={a()}>y</Show>}</div>;
declare function a(): boolean;
