// `SOLID_COMPILER_PIPELINE` routes `transform` (legacy by default, the rebuild under `new` and
// `both`). The binding reads the variable once per process, so each pipeline runs in a child
// process, and every pipeline must return the same result for every mode.

const { execFileSync, spawnSync } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const source = `
import { For } from "solid-js";
export const List = (props) => (
  <ul class="list" onClick={props.onClick}>
    <For each={props.items}>{item => <li title={item.title}>{item.name}</li>}</For>
    {props.footer}
  </ul>
);
`;

const modes = {
  dom: { generate: "dom" },
  "dom-hydratable": { generate: "dom", hydratable: true },
  "dom-dev": { generate: "dom", dev: true, sourceMap: true },
  ssr: { generate: "ssr" },
  "ssr-hydratable": { generate: "ssr", hydratable: true },
  universal: { generate: "universal", moduleName: "./renderer" },
  dynamic: {
    generate: "dynamic",
    moduleName: "./renderer",
    renderers: [{ name: "dom", moduleName: "@solidjs/web", elements: ["ul"] }]
  },
  // Dev dynamic output without hydration: its DOM half has dev checks, as `generate: "dom"`
  // does (simplification step 19).
  "dynamic-dev": {
    generate: "dynamic",
    moduleName: "./renderer",
    dev: true,
    renderers: [{ name: "dom", elements: ["ul"] }]
  },
  "parse error": { generate: "dom", code: "export const x = <div>;" }
};

const script = `
const compiler = require(${JSON.stringify(path.join(__dirname, ".."))});
const modes = JSON.parse(process.argv[1]);
const results = {};
for (const [name, { code, ...options }] of Object.entries(modes)) {
  try {
    results[name] = compiler.transform(code ?? ${JSON.stringify(source)}, { filename: "/src/list.jsx", ...options });
  } catch (error) {
    results[name] = { error: error.message };
  }
}
process.stdout.write(JSON.stringify(results));
`;

function environment(pipeline, stats) {
  const env = { ...process.env };
  delete env.SOLID_COMPILER_PIPELINE;
  delete env.SOLID_COMPILER_STATS;
  if (pipeline) env.SOLID_COMPILER_PIPELINE = pipeline;
  if (stats) env.SOLID_COMPILER_STATS = stats;
  return env;
}

function run(pipeline) {
  const env = environment(pipeline);
  const out = execFileSync(process.execPath, ["-e", script, JSON.stringify(modes)], { env });
  return JSON.parse(out.toString());
}

describe("SOLID_COMPILER_PIPELINE routing of transform", () => {
  const unset = run(undefined);

  it("compiles every mode by default", () => {
    for (const name of Object.keys(modes)) {
      if (name === "parse error") expect(unset[name].error).toBeTruthy();
      else expect(unset[name].code).toBeTruthy();
    }
  });

  // Legacy differs from the rebuild where `docs/simplification.md` changes the output on
  // purpose. Here that is step 18: in dynamic mode legacy suffixes the universal renderer's
  // helpers the DOM has no helper of that name for (`_$createElement2`); and step 19: legacy's
  // dynamic DOM half writes no dev checks (`dynamic-dev`).
  const unsuffixed = results =>
    Object.fromEntries(
      Object.entries(results).map(([name, result]) => [
        name,
        result.code
          ? {
              ...result,
              code: result.code.replace(
                /_\$(createElement|createTextNode|insertNode|setProp)2\b/g,
                "_$$$1"
              )
            }
          : result
      ])
    );

  it.each(["legacy", "new", "both"])("%s returns the default's results", pipeline => {
    const results = run(pipeline);
    if (pipeline === "new") return expect(results).toEqual(unset);
    // `both` fails a module the two compile differently, as it is meant to until it is retired
    // (`docs/legacy-removal.md` step 2).
    if (pipeline === "both") {
      expect(results.dynamic.error).toMatch(/output differs from legacy/);
      expect(results["dynamic-dev"].error).toMatch(/output differs from legacy/);
      results.dynamic = unset.dynamic;
    } else {
      expect(results["dynamic-dev"].code).not.toEqual(unset["dynamic-dev"].code);
    }
    results["dynamic-dev"] = unset["dynamic-dev"];
    expect(unsuffixed(results)).toEqual(unsuffixed(unset));
  });
});

// The WASI binding never sees the host process exit, so it ignores the
// variable (see src/stats.rs).
const describeNative = process.env.SOLID_COMPILER_TEST_WASI ? describe.skip : describe;

describeNative("SOLID_COMPILER_STATS", () => {
  const spawn = (pipeline, stats) =>
    spawnSync(process.execPath, ["-e", script, JSON.stringify(modes)], {
      env: environment(pipeline, stats),
      encoding: "utf8"
    });

  it("appends one JSON line per process to the file it names", () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "solid-compiler-stats-"));
    const file = path.join(dir, "stats.jsonl");
    try {
      expect(spawn("new", file).status).toBe(0);
      expect(spawn("both", file).status).toBe(0);
      const lines = fs.readFileSync(file, "utf8").trim().split("\n").map(JSON.parse);
      expect(lines).toHaveLength(2);
      for (const { modes: counts, refusals } of lines) {
        expect(counts).toEqual({
          // dom, dom-dev and the parse error, which the rebuild reports.
          dom: { rebuilt: 3, fallback: 0 },
          "dom-hydratable": { rebuilt: 1, fallback: 0 },
          ssr: { rebuilt: 1, fallback: 0 },
          "ssr-hydratable": { rebuilt: 1, fallback: 0 },
          universal: { rebuilt: 1, fallback: 0 },
          dynamic: { rebuilt: 2, fallback: 0 }
        });
        expect(refusals).toEqual([]);
      }
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it("prints to stderr for 1, and nothing when unset or on legacy", () => {
    expect(spawn("new", "1").stderr).toContain(
      "[@solidjs/compiler stats] transform: 9 rebuilt, 0 legacy fallback"
    );
    expect(spawn("new", undefined).stderr).not.toContain("@solidjs/compiler stats");
    expect(spawn("legacy", "1").stderr).not.toContain("@solidjs/compiler stats");
  });
});
