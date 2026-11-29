// `SOLID_COMPILER_PIPELINE` routes `transform` (legacy by default, the rebuild under `new` and
// `both`). The binding reads the variable once per process, so each pipeline runs in a child
// process, and every pipeline must return the same result for every mode.

const { execFileSync } = require("child_process");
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
  dynamic: { generate: "dynamic", moduleName: "./renderer" },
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

function run(pipeline) {
  const env = { ...process.env };
  delete env.SOLID_COMPILER_PIPELINE;
  if (pipeline) env.SOLID_COMPILER_PIPELINE = pipeline;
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

  it.each(["legacy", "new", "both"])("%s returns the default's results", pipeline => {
    expect(run(pipeline)).toEqual(unset);
  });
});
