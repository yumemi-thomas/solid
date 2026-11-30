// `prop:` names that are not identifiers are written as computed members (`_el$["max-length"]`);
// legacy wrote `_el$.max-length`, which does not parse. Static, dynamic, and beside a spread.
import { store } from "./state";

export const a = <my-el prop:max-length={store.n} prop:aria-x="1" prop:value={store.v} />;
export const b = <my-el prop:data-one={1} prop:a-b={store.ab} {...store.rest} />;
export const c = <input prop:x-y={store.xy} />;
