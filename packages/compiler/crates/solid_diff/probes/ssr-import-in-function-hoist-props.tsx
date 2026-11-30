// solid-fuzz finding (seed 0x2, iterations 4409, 7683, 13233, 16007, 17413, 19769, 26831,
// 29517, 8503): every SSR task with `hoistProps`.
// An `import` inside a function body. It is not valid JavaScript, but oxc parses it without an
// error. Legacy treats the import binding as a local of the function and hoists the props
// getter (`new _P$(cn)` with `const cn = this[_m$]`). The rebuild reports the compile error
// "import and export declarations are only allowed at the top level of a module"
// (`solid/module-declaration-position`).
export const t = props => {
  import { cn } from "./cn";
  return <i title={cn()} {...props} />;
};
