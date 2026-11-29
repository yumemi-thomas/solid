import { store } from "./s";

// A ref function, applied once, may hold roots.
export const a = <div ref={(el) => el.append(<i>{store.a}</i>)} />;
export const b = <Comp ref={(el) => el.append(<b>{store.b}</b>)} />;
