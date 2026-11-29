// Probes every eligibility branch of the lazy pass; legacy and the rebuild must agree.
import { lazy, lazyModule, createSignal } from "solid-js";
import { clientOnly } from "@solidjs/web";
import { lazy as aliased } from "solid-js";
import * as Solid from "solid-js";

const A = lazy(() => import("./a"));
const B = lazy(() => import("./b"), { export: "B" });
const C = lazy(() => import("./c"), ...rest);
const D = lazy(() => import("./d"), {}, "already");
const E = lazyModule(() => import("./e"));
const F = lazyModule(() => import("./f"), "already");
const G = clientOnly(() => import("./g"));
const H = clientOnly(() => import("./h"), { lazy: true });
const I = lazy(function () {
  return import("./i");
});
const J = lazy(() => {
  return import("./j");
});
const K = lazy(() => {
  const x = 1;
  return import("./k");
});
const L = lazy(() => import("./l", { with: { type: "json" } }));
const M = lazy(() => import(`./m`));
const N = lazy(() => import(name));
const O = aliased(() => import("./o"));
const P = Solid.lazy(() => import("./p"));
const Q = lazy();
const R = lazy(async () => import("./r"));
const S = lazy(() => import("\uD800x"));
const T = lazy(() => import("./t").then(m => m));
function shadow(lazy: any) {
  return lazy(() => import("./shadowed"));
}
const nested = lazy(() => import("./outer"), { fallback: lazy(() => import("./inner")) });
export const View = () => <div>{lazy(() => import("./in-jsx"))}</div>;
