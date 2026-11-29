import { store } from "./s";

// An assignable ref target is read twice (its value, then the assignment): JSX in it would be
// lowered twice.
export const a = <div ref={store.refs[<u /> ? 0 : 1]} />;
