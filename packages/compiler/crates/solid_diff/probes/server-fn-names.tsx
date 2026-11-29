// Function-level "use server" sites: names, ordinals, positions, and what bubbling does.
import { action, query } from "@solidjs/router";
import { db } from "./db";

export const save = async (id: number) => {
  "use server";
  return db.save(id);
};

export async function load(id: string): Promise<string> {
  "use server";
  return db.load(id);
}

export default async function remove<T>(id: T): Promise<void> {
  "use server";
  await db.remove(id);
}

const named = async function submit() {
  "use server";
  return 1;
};
const submit = async function submit() {
  "use server";
  return 2;
};

export const handlers = {
  save: async () => {
    "use server";
  },
  "not-an-identifier": async () => {
    "use server";
  },
  [Symbol.iterator]: async () => {
    "use server";
  },
  nested: { deep: { deeper: async () => { "use server"; } } },
  method() {
    const inside = async () => {
      "use server";
      return 3;
    };
    return inside;
  },
};

class Api {
  save = async () => {
    "use server";
  };
  static load = async () => {
    "use server";
  };
  accessor stored = async () => {
    "use server";
  };
  run() {
    return async () => {
      "use server";
    };
  }
  get getter() {
    return function namedInGetter() {
      "use server";
    };
  }
}

export function makeA() {
  async function submit() {
    "use server";
    return "a";
  }
  return submit;
}

export function makeB() {
  const submit = async () => {
    "use server";
    return "b";
  };
  return submit;
}

function outer() {
  function inner() {
    function innermost() {
      "use server";
    }
    return innermost;
  }
  return inner;
}

register(async () => {
  "use server";
});
register(async () => {
  "use server";
});
register(async function handler() {
  "use server";
});

export const wrapped = (async () => {
  "use server";
}) as unknown as () => Promise<void>;

export const viaAction = action(async (form: FormData) => {
  "use server";
  return form.get("x");
});
export const viaQuery = query(async (key: string) => {
  "use server";
  return db.load(key);
}, "key");

const résumé = async () => {
  "use server";
};
const $dollar_ = async () => {
  "use server";
};

const already = async () => {
  "use server";
  const nested = async () => {
    "use server";
  };
  return nested;
};

const expressionBody = async () => "use server";

export const serverFunction_1 = 1;
const registerServerReference_1 = 2;
label_1: for (;;) break label_1;
