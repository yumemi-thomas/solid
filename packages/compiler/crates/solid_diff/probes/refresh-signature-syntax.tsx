export const Exprs = (props) => {
  const a = - -x + + +y - -1 + (-1) ** 2 + 2 ** -1 + (a ** b) ** c;
  const b = 5 .toFixed(1) + 5.5.toFixed() + 0x10.toString() + 1_000 .valueOf();
  const c = new (f())() + new (a.b().c)() + new a.b.C() + new (a?.b)();
  const d = (a?.b)() + a?.b?.(c)?.[d] + (a ?? b) || c + ((a || b) ?? c) + (a ?? (b && c));
  const e = a ? b ? c : d : e ? f : g;
  const f = (a, b), g = (a = 1), h = typeof a + void 0 + delete a.b + !a + ~a;
  const i = a++ + ++a + a.b-- + --a[b];
  const j = a in b, k = a instanceof B;
  const l = `x${a}y${`z${b}`}` + tag`q${a}` + tag<string>`r` + String.raw`\n`;
  const m = /re[g]/gi.test(s) + 10n + 0b1 + 1e3 + 'single' + "double";
  const n = [, a, , ...b] + [...c] + [a,] + [];
  const o = { a, b: 1, [c]: 2, "d": 3, 4: 5, ...e, get f() { return 1; }, set g(v) {}, h() {}, async *i() {}, async j() {} };
  const { p, q: { r = 1 }, ...s } = o;
  const [t, , u = 2, ...v] = n;
  const w = async () => await a, x2 = () => ({}), y2 = () => ({}).a, z2 = () => (a, b);
  const fn = function () {}, gen = function* named() { yield; yield* a; yield b; };
  const cls = class extends (a, B) {};
  const chain = a?.[0]?.b!.c;
  const nonNull = a!.b!;
  const imp = import("./x"), meta = import.meta.url, target = function () { return new.target; };
  const assigned = (a += 1, a -= 1, a **= 2, a ??= 3, a ||= 4, a &&= 5, a >>>= 1);
  const bits = a | b ^ c & d << 1 >> 2 >>> 3;
  const cmp = a == b != c === d !== e < f <= g > h >= i;
  const arith = a + b * c / d % e - f;
  const logical = a && (b || c) || d && e;
  const seq = (a, b, c);
  (function iife() {})();
  ({ a } = b);
  (class {});
  [a, b] = [b, a];
  return null;
};

export const Stmts = () => {
  let a, b = 1, c;
  var d;
  for (let i = 0, j = 1; i < j; i++, j--) {}
  for (;;) break;
  for (a in b) continue;
  for (const [k, v] of Object.entries(o)) {}
  const loop = async () => {
    for await (const x of y) {}
  };
  label: for (;;) {
    continue label;
  }
  while (a) a--;
  do a++; while (a < 10);
  do {
    a++;
  } while (a < 10);
  if (a) b(); else if (c) d(); else e();
  if (a) {
    b();
  } else {
    c();
  }
  try {} catch (e) {} finally {}
  try {} catch {}
  switch (a) {
    case 1:
    case 2: {
      break;
    }
    default:
      throw new Error("x");
  }
  debugger;
  ;
  {
    nested();
  }
  {}
  class K extends Base {
    static #count = 0;
    #priv;
    static {
      K.#count++;
    }
    field: number = 1;
    static s;
    [computed]() {}
    get g() { return this.#priv; }
    set g(v) { this.#priv = v; }
    static async *gen() {}
    constructor() {
      super();
      #priv in this;
    }
  }
  function inner<T>(x: T): T {
    return x;
  }
  return;
};

export const Jsx = (props: Props) => (
  <Comp<string>
    a="1"
    b={2}
    c={<span />}
    d={<>frag</>}
    xlink:href="#"
    {...props}
    e
  >
    text with   spaces
    {...children}
    <ns.Member.Deep />
    <this.el />
    <>
      <></>
    </>
    {cond && <a href={url}>link</a>}
  </Comp>
);

export const Types = <T extends string | number = string, U = T[]>(props: {
  a: string;
  b?: number,
  c: readonly string[];
  d: [string, number?, ...boolean[]];
  e: (string | number)[];
  f: A & B;
  g: "lit" | 1 | true;
  h: typeof props;
  i: keyof T;
  j: T["a"];
  k: (x: number) => void;
  l: T extends string ? 1 : 2;
  m: { [K in keyof T]: T[K] };
  n: `tpl${string}`;
  o: unknown | never | any | void | undefined | null | object | symbol | bigint | this;
  p: ns.Type<T, U>;
  q: (A | B)[];
  r: (() => void)[];
  s: {};
}): JSX.Element => {
  const cast = props as unknown as Record<string, T>;
  const sat = props satisfies object;
  const inst = make<T>;
  const typed: Map<string, number> = new Map<string, number>();
  let definite!: number;
  return <div>{cast}{sat}{inst}{typed}</div>;
};
