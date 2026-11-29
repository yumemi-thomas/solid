// Event handlers: delegated or not, resolvable or wrapped, bound data, and `delegateEvents`.
declare const handler: (e: Event) => void, getHandler: () => (e: Event) => void, data: number;
function named(e: Event) {}
const arrowConst = (e: Event) => {};
let reassignable = (e: Event) => {};
export const delegated = <button onClick={() => {}}>a</button>;
export const delegatedNamed = <button onClick={named}>b</button>;
export const delegatedConst = <button onClick={arrowConst}>c</button>;
export const delegatedUnknown = <button onClick={handler}>d</button>;
export const delegatedCall = <button onClick={getHandler()}>e</button>;
export const delegatedBound = <button onClick={[handler, data]}>f</button>;
export const delegatedBoundOnly = <button onClick={[handler]}>g</button>;
export const native = <div onScroll={() => {}} />;
export const nativeUnknown = <div onScroll={handler} />;
export const nativeBound = <div onScroll={[handler, data]} />;
export const nativeBoundOnly = <div onScroll={[getHandler()]} />;
export const several = <input onInput={handler} onFocus={named} onKeyDown={() => {}} onPointerDown={handler} />;
export const reassigned = <button onClick={reassignable}>h</button>;
export const lowercase = <button onclick={handler}>i</button>;
export const nested = <div><button onClick={handler}>j</button><input onChange={handler} /></div>;
export const withAttributes = <button onClick={handler} title={getHandler()} class="x">k</button>;
