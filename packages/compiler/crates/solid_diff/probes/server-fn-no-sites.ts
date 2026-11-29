// Mentions "use server" without a directive: bubbling still rewrites every declaration.
export function exported(a: string): string;
export function exported(a: number): number;
export function exported(a: any) {
  return a;
}
export default function main<T>(this: Window, x: T): T {
  function inner(): void {}
  {
    function inBlock() {}
  }
  return x;
}
declare function ambient(): void;
declare module "m" {
  function inModule(): void;
}
namespace N {
  export function inNamespace() {}
}
const s = "use server";
