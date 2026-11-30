import { store } from "./s";

// An assignable ref target holding JSX is read once and applied when it is callable, with no
// assignment fallback (legacy read it twice, and built the JSX twice).
export const a = <div ref={store.refs[<u /> ? 0 : 1]} />;
export const b = <div ref={<i /> as any} />;
export const c = <C ref={store.refs[<u /> ? 0 : 1]} />;
export const d = <C ref={<i />} />;
