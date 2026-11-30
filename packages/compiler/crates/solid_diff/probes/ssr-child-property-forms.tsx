// A boolean child property renders nothing on the server, as a boolean child does (legacy
// wrote `_$escape(true)`, which renders nothing). A hydratable `textContent` writes
// `value || " "` whole: no condition inside it is lowered on its own (Babel lowers an `&&`).
export const boolean = <div textContent={true} />;
export const html = <div innerHTML={false} />;
export const conditional = <div textContent={c() ? "a" : "b"} />;
export const logical = <div textContent={a() && b()} />;
declare const a: () => string, b: () => string, c: () => boolean;
