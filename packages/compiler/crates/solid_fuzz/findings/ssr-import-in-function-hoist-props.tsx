// solid-fuzz finding (seed 0x2, iterations 4409, 7683, 13233, 16007, 17413, 19769, 26831,
// 29517, 8503): every SSR task with `hoistProps`.
// An `import` inside a function body. It is not valid JavaScript, but oxc parses it without an
// error and both compilers compile the module. Legacy treats the import binding as a local of
// the function and hoists the props getter (`new _P$(cn)` with `const cn = this[_m$]`); the
// rebuild treats it as module-level and leaves the getter inline (`{ get s() { return cn(); } }`).
// The rebuild should refuse a module with a non-top-level import.
export const t = props => {
  import { cn } from "./cn";
  return <i title={cn()} {...props} />;
};
