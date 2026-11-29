import { store } from "./s";

// A third element of a bound handler is dropped: legacy never lowers its JSX.
export const a = <button onClick={[store.f, store.d, <i />]} />;
