// Only top-level imports count; a dynamic import and a re-export do not.
export { createSignal } from "solid-js";
const mod = await import("solid-js");
const [count] = mod.createSignal(0);
