// Probes the enclosing-function prefix: components, named and anonymous functions, classes.
import { createSignal, createMemo, createStore } from "solid-js";

export function createCounter() {
  const [value, setValue] = createSignal(0);
  return { value, twice: createMemo(() => value() * 2) };
}
function Counter() {
  const [n] = createSignal(0);
  return <div>{n()}</div>;
}
const useTheme = () => {
  const [theme] = createSignal("d");
  return theme;
};
const Themed = () => {
  const [theme] = createSignal("d");
  return <span>{theme()}</span>;
};
const wrapped = (() => {
  const [w] = createSignal(0);
  return w;
}) as any;
const named = function inner() {
  const [i] = createSignal(0);
  return i;
};
const Upper = function lower() {
  const [l] = createSignal(0);
  return l;
};
const api = {
  createThing() {
    const [t] = createSignal(0);
    return t;
  },
  arrow: () => {
    const [x] = createSignal(0);
    return x;
  },
  "quoted": function () {
    const [q] = createSignal(0);
    return q;
  },
  [computed]: () => {
    const [cmp] = createSignal(0);
    return cmp;
  },
  get value() {
    const [g] = createSignal(0);
    return g;
  },
  set value(v) {
    const [s] = createSignal(v);
  }
};
class Store {
  count = createSignal(0);
  static total = createMemo(() => 1);
  #secret = createSignal(0);
  "quoted" = createSignal(0);
  [computed] = createSignal(0);
  handler = () => {
    const [h] = createSignal(0);
    return h;
  };
  accessor acc = createSignal(0);
  @decorate(createSignal(0)) decorated = createSignal(0);
  init() {
    const [x] = createSignal(1);
    return x;
  }
  constructor() {
    const [ctor] = createSignal(0);
  }
  static {
    const [block] = createSignal(0);
  }
}
function createOuter() {
  class Inner {
    field = createSignal(0);
    method() {
      const [m] = createSignal(0);
    }
  }
  const obj = { prop: createSignal(0) };
  function Nested() {
    const [component] = createSignal(0);
    const inside = () => {
      const [anon] = createSignal(0);
    };
  }
  return [Inner, obj];
}
function createList() {
  const rows = items.map(item => {
    const [sel] = createSignal(false);
    return sel;
  });
  const helper = () => {
    const [inner] = createSignal(0);
    return inner;
  };
  const later = function () {
    const [inherited] = createSignal(0);
  };
  return [rows, helper];
}
function List() {
  const rows = items.map(item => {
    const [sel] = createSignal(false);
    return sel;
  });
  return rows;
}
function defaults(param = createSignal(0), { a = createSignal(1) } = {}) {
  const { b = createSignal(2) } = {};
  const [c = createSignal(3)] = [];
  const named = (d = createSignal(4)) => d;
}
const createFactory = () => () => {
  const [deep] = createSignal(0);
};
const decl = createStore({ n: 1 }), fn = () => {
  const [multi] = createSignal(0);
};
export default function () {
  const [anonymousDefault] = createSignal(0);
}
function shadow(createSignal) {
  const [shadowed] = createSignal(0);
}
function local() {
  const createSignal = () => 1;
  const [localShadow] = createSignal();
}
const Ünïcode = () => {
  const [ñame] = createSignal(0);
};
const ünïcode = () => {
  const [名前] = createSignal(0);
  const 𝒮 = createMemo(() => 1);
  const obj = { "🚀": createSignal(0), "ab": createSignal(0), "lone\uD800": createSignal(0) };
};
const _private = () => {
  const [p] = createSignal(0);
};
const $dollar = () => {
  const [p] = createSignal(0);
};
export const View = () => <div onClick={() => { const [clicked] = createSignal(0); }}>{(() => { const [jsx] = createSignal(0); return jsx(); })()}</div>;
