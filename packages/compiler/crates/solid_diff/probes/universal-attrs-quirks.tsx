// solid-fuzz findings (seeds 0x2, 0x3, 0x5eed): legacy's universal transform takes `ref`
// before it folds (`ref={``}` is the ref protocol), writes a bare `children` as a prop, and sets
// a literal `ref` beside a spread with `setProp`.
export const a = () => <svg ref="" {...s}></svg>;
export const b = () => <h1><e children /></h1>;
export const c = () => <div ref={``}></div>;
