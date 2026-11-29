// Probes every primitive, argument shape and options literal of the source-names pass.
import {
  createSignal,
  createMemo,
  createStore,
  createProjection,
  createOptimistic,
  createOptimisticStore,
  createEffect,
  createRoot,
  createContext
} from "solid-js";
import { createSignal as sig } from "solid-js";
import * as Solid from "solid-js";
import * as S from "@solidjs/signals";
import { createMemo as otherMemo } from "other-lib";
import Default from "solid-js";

const [count, setCount] = createSignal(0);
const [empty] = createSignal();
const [, setOnly] = createSignal(1);
const { value } = createSignal(2);
const [[nested]] = createSignal(3);
const [rest, ...others] = createSignal(4);
let tripled = createMemo(() => 2);
var quad = createMemo(() => 3);
export const exported = createMemo(() => 4);
const [opt] = createOptimistic(0);
const [optEmpty] = createOptimistic();
const proj = createProjection(d => {}, {});
const projShort = createProjection(d => {});
const projBare = createProjection();
const projFull = createProjection(d => {}, {}, { equals: false });
const [store, setStore] = createStore({ a: 1 });
const [shallow] = createStore({ a: 1 }, { shallow: true });
const [shallowNamed] = createStore({ a: 1 }, { shallow: true, name: "mine" });
const [onlyNamed] = createStore({ a: 1 }, { name: "mine" });
const [derived] = createStore(d => { d.x = 1; }, { x: 0 });
const [derivedFn] = createStore(function (d) {}, { x: 0 }, { name: "kept" });
const [derivedTs] = createStore((d => {}) as any, { x: 0 });
const [seedEmpty] = createStore(deriveFn, {});
const [seedObject] = createStore(deriveFn, { todos: [] });
const [seedSpread] = createStore(deriveFn, { ...spread });
const [seedOpaque] = createStore(deriveFn, seed);
const [three] = createStore(deriveFn, seed, {});
const [four] = createStore(deriveFn, seed, {}, extra);
const [noArgs] = createStore();
const [spreadFirst] = createStore(...args);
const [optStore] = createOptimisticStore({ a: 1 });
const [optStoreDerived] = createOptimisticStore(async d => {}, []);
const explicit = createMemo(() => 1, { name: "explicit" });
const quoted = createMemo(() => 1, { "name": "quoted" });
const computedKey = createMemo(() => 1, { ["name"]: "computed" });
const dynamicKey = createMemo(() => 1, { [key]: "dynamic" });
const spreadOptions = createMemo(() => 1, { ...opts });
const spreadAfterName = createMemo(() => 1, { name: "x", ...opts });
const opaque = createMemo(() => 1, opts);
const wrappedOptions = createMemo(() => 1, { equals: false } as const);
const satisfiedOptions = createMemo(() => 1, { equals: false } satisfies object);
const [spreadArgs] = createSignal(...args);
const [spreadValue] = createSignal(...args, { name: "x" });
const [eq] = createSignal(1, { equals: false });
const [withLoc] = createSignal(1, { loc: "mine:1:1" });
const [both] = createSignal(1, { loc: "mine:1:1", name: "both" });
const [nameLast] = createSignal(1, { equals: false, name: "last", internal: true });
const [twoNames] = createSignal(1, { name: "a", name: "b" });
const [extraArgs] = createSignal(1, {}, extra);
const a = createMemo<number>(() => 1) as any;
const b = createMemo(() => 1) satisfies unknown;
const c = createMemo(() => 1)!;
const d = <any>createMemo(() => 1);
const e = (createMemo(() => 1));
const [aliased] = sig(0);
const [namespaced] = Solid.createSignal(0);
const [signals] = S.createMemo(() => 1);
const [notPrimitive] = S.notAPrimitive(0);
const [computedMember] = S["createSignal"](0);
const [optionalCall] = createSignal?.(0);
const [optionalMember] = S?.createSignal(0);
const [foreign] = otherMemo(0);
const [defaulted] = Default.createSignal(0);
const [mine] = createCounter(0);
const dispose = createRoot(d => d);
const Ctx = createContext();
createEffect(() => 1, () => {});
createSignal(3);
use(createSignal(4));
let late;
late = createSignal(5);
const state = {
  count: createSignal(0),
  "total": createMemo(() => 1),
  ["computed"]: createSignal(0),
  [dynamic]: createSignal(0),
  10: createSignal(0),
  shorthand,
  get getter() { return createSignal(0); },
  method() { const [m] = createSignal(0); return m; },
  inner: { deeper: createSignal(0) },
  cast: createSignal(0) as any
};
const outer = createMemo(() => 1, { equals: (x, y) => { const [inside] = createSignal(0); return x === y; } });
const holder = createMemo(() => 1, { name: "kept", nested: createSignal(0) });
const fromNested = createSignal(createSignal(0));
