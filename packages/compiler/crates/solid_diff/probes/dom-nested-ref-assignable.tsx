import { store } from "./s";

// An assignable ref target holding JSX has its object and key evaluated once, into temps, and
// keeps its assignment fallback (legacy read the target twice, and built the JSX twice).
export const a = <div ref={store.refs[<u /> ? 0 : 1]} />;
export const b = <div ref={<i /> as any} />;
export const c = <C ref={store.refs[<u /> ? 0 : 1]} />;
export const d = <C ref={<i />} />;
