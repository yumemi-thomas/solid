// `transform`'s `passes` option: lazy and refresh run on the parse the JSX
// transform compiles, with one print. The result must be what the three
// exports chained give (`transformLazy` → `transformRefresh` → `transform`),
// as `@solidjs/vite-plugin` calls them. Without `dev` no output holds a
// source position, so the code must be the same bytes; refresh signatures
// differ only where lazy rewrote the module first (the chain then hashes
// lazy's printed code, the one call the source). `solid-diff --passes`
// checks the dev output, the maps and every corpus module.

const fs = require("fs");
const path = require("path");

const compilerDir = path.resolve(__dirname, "..");
const { transform, transformLazy, transformRefresh } = require(compilerDir);

const REFRESH = { bundler: "vite", fixRender: true, importSource: "solid-js/refresh" };

function fixtures(dir) {
  const root = path.join(__dirname, dir, "fixtures");
  return fs
    .readdirSync(root, { withFileTypes: true })
    .filter(entry => entry.isDirectory())
    .flatMap(entry => {
      const file = ["code.js", "code.jsx", "code.ts", "code.tsx"]
        .map(name => path.join(root, entry.name, name))
        .find(file => fs.existsSync(file));
      return file ? [{ name: `${dir}/${entry.name}`, file }] : [];
    });
}

function chained(code, options, ssr) {
  const filename = options.filename;
  code = transformLazy(code, { filename }).code;
  if (!ssr) code = transformRefresh(code, { filename, jsx: false, ...REFRESH }).code;
  return transform(code, options).code;
}

const signatures = code => code.replace(/signature: "[0-9a-f]+"/g, "signature: #");

// The code, or the error message (the same compile error from either path).
function outcome(run) {
  try {
    return run();
  } catch (error) {
    return `error: ${error.message}`;
  }
}

describe("transform passes", () => {
  const inputs = [...fixtures("refresh"), ...fixtures("lazy")];

  for (const ssr of [false, true]) {
    for (const { name, file } of inputs) {
      it(`${ssr ? "ssr" : "dom"}: ${name} matches the chained exports`, () => {
        const source = fs.readFileSync(file, "utf8");
        const options = {
          filename: `src/${path.basename(path.dirname(file))}${path.extname(file)}`,
          generate: ssr ? "ssr" : "dom",
          hydratable: true
        };
        const passes = ssr ? { lazy: true } : { lazy: true, refresh: REFRESH };
        const expected = outcome(() => chained(source, options, ssr));
        const actual = outcome(() => transform(source, { ...options, passes }).code);
        const lazied = transformLazy(source, { filename: options.filename }).code !== source;
        if (lazied) {
          expect(signatures(actual)).toBe(signatures(expected));
        } else {
          expect(actual).toBe(expected);
        }
      });
    }
  }

  it("maps the output to the source", () => {
    const source =
      "import { lazy } from 'solid-js';\nconst L = lazy(() => import('./x'));\nexport const App = () => <div>{L}</div>;\n";
    const { map } = transform(source, {
      filename: "src/app.jsx",
      sourceMap: true,
      passes: { lazy: true, refresh: REFRESH }
    });
    const parsed = JSON.parse(map);
    expect(parsed.sources).toEqual(["src/app.jsx"]);
    expect(parsed.sourcesContent).toEqual([source]);
  });

  it("accepts `refresh: true` for transformRefresh's defaults", () => {
    const source = "export const App = () => <div />;\n";
    const options = { filename: "src/app.jsx" };
    const expected = transform(transformRefresh(source, { ...options, jsx: false }).code, options);
    expect(transform(source, { ...options, passes: { refresh: true } }).code).toBe(expected.code);
  });

  it("leaves the output alone without passes", () => {
    const source = "export const App = () => <div />;\n";
    const options = { filename: "src/app.jsx" };
    expect(transform(source, { ...options, passes: {} }).code).toBe(
      transform(source, options).code
    );
  });

  it("validates the option", () => {
    const options = { filename: "src/app.jsx" };
    expect(() => transform("", { ...options, passes: [] })).toThrow(
      /`passes` option must be an object/
    );
    expect(() => transform("", { ...options, passes: { dce: true } })).toThrow(
      /unknown pass `dce`/
    );
    expect(() => transform("", { ...options, passes: { lazy: 1 } })).toThrow(
      /`passes.lazy` must be boolean/
    );
    expect(() => transform("", { ...options, passes: { refresh: { filename: "x" } } })).toThrow(
      /unknown `passes.refresh` option `filename`/
    );
    expect(() =>
      transform("", { ...options, passes: { refresh: { bundler: "webpack" } } })
    ).toThrow(/`bundler` option must be "vite" or "standard"/);
  });
});
