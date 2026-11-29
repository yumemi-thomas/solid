// Corpus gate: compiles real-world Solid code with the native compiler and
// records one verdict per (file, task) in a committed ledger.
//
// The ledger stores a short hash of each output, never the output itself, so
// third-party code never enters this repository. Any hash that moves fails
// the gate until the change is reviewed and accepted with `--update`.
// For the JSX tasks it also records how the output compares with
// @solidjs/babel-plugin after the parity harness's normalization.

const crypto = require("crypto");
const fs = require("fs");
const path = require("path");
const { execFileSync } = require("child_process");

const corpusDir = __dirname;
const compilerDir = path.resolve(corpusDir, "..");
const cacheDir = path.join(corpusDir, ".cache");
const ledgerDir = path.join(corpusDir, "ledger");
const { sources } = JSON.parse(fs.readFileSync(path.join(corpusDir, "sources.json"), "utf8"));

const JSX_FILE = /\.[jt]sx$/;
const SCRIPT_FILE = /\.[cm]?[jt]s$/;
const SERVER_DIRECTIVE = /["']use server["']/;
const SKIP_DIR = /(^|\/)(node_modules|dist|\.output|\.vinxi|\.solid|build|coverage)\//;
const SKIP_FILE = /\.d\.[cm]?ts$/;

// Element names the `dynamic` task routes to the DOM renderer: every HTML and
// SVG element, so only custom tags reach the universal renderer. A frozen
// list, so the task's meaning never shifts under the ledger.
const DOM_ELEMENTS = (
  "a abbr address area article aside audio b base bdi bdo blockquote body br button canvas " +
  "caption cite code col colgroup data datalist dd del details dfn dialog div dl dt em embed " +
  "fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 head header hgroup hr html i " +
  "iframe img input ins kbd label legend li link main map mark menu meta meter nav noscript " +
  "object ol optgroup option output p picture pre progress q rp rt ruby s samp script search " +
  "section select slot small source span strong style sub summary sup table tbody td template " +
  "textarea tfoot th thead time title tr track u ul var video wbr " +
  "altGlyph altGlyphDef altGlyphItem animate animateColor animateMotion animateTransform " +
  "circle clipPath color-profile cursor defs desc ellipse feBlend feColorMatrix " +
  "feComponentTransfer feComposite feConvolveMatrix feDiffuseLighting feDisplacementMap " +
  "feDistantLight feDropShadow feFlood feFuncA feFuncB feFuncG feFuncR feGaussianBlur " +
  "feImage feMerge feMergeNode feMorphology feOffset fePointLight feSpecularLighting " +
  "feSpotLight feTile feTurbulence filter font font-face font-face-format font-face-name " +
  "font-face-src font-face-uri foreignObject g glyph glyphRef hkern image line " +
  "linearGradient marker mask metadata missing-glyph mpath path pattern polygon polyline " +
  "radialGradient rect set stop svg switch symbol text textPath tref tspan use view vkern"
).split(" ");

// --- Tasks ------------------------------------------------------------------
//
// `jsx/*` tasks call `transform()` alone and are compared with Babel.
// The pass tasks call one napi pass each. `vite/*` tasks chain the passes the
// way @solidjs/vite-plugin does today; a rebuilt pipeline must keep them.

const jsxTasks = {
  "jsx/dom": {},
  "jsx/dom-hydratable": { hydratable: true },
  "jsx/dom-hydratable-dev": { hydratable: true, dev: true },
  "jsx/ssr": { generate: "ssr" },
  "jsx/ssr-hydratable": { generate: "ssr", hydratable: true },
  "jsx/universal": { generate: "universal", moduleName: "r-custom" },
  "jsx/dynamic": {
    generate: "dynamic",
    moduleName: "r-custom",
    renderers: [{ name: "dom", moduleName: "@solidjs/web", elements: DOM_ELEMENTS }]
  }
};

const refreshOptions = {
  bundler: "vite",
  fixRender: true,
  jsx: false,
  importSource: "solid-js/refresh"
};

const TASKS = [
  ...Object.keys(jsxTasks),
  "lazy",
  "refresh",
  "server-fn/server",
  "server-fn/client",
  "vite/client-dev",
  "vite/ssr"
];

function appliesTo(task, file, source) {
  if (task.startsWith("server-fn/")) return SERVER_DIRECTIVE.test(source);
  return JSX_FILE.test(file);
}

function runTask(compiler, task, file, source) {
  const filename = file;
  if (task in jsxTasks) {
    const result = compiler.transform(source, { filename, ...jsxTasks[task] });
    return { code: result.code, css: result.css };
  }
  switch (task) {
    case "lazy":
      return { code: compiler.transformLazy(source, { filename }).code };
    case "refresh":
      return { code: compiler.transformRefresh(source, { filename, ...refreshOptions }).code };
    case "server-fn/server":
    case "server-fn/client": {
      const mode = task.slice("server-fn/".length);
      // A virtual absolute path: server-function ids hash the path relative to `root`, so a
      // relative filename would make them depend on the checkout location.
      const result = compiler.transformDirectives(source, {
        filename: `/${filename}`,
        root: "/",
        mode
      });
      return {
        code: result.valid ? result.code : "<invalid>",
        meta: JSON.stringify(result.functions)
      };
    }
    case "vite/client-dev":
    case "vite/ssr": {
      const ssr = task === "vite/ssr";
      const maps = [];
      let code = source;
      const lazy = compiler.transformLazy(code, { filename, sourceMap: true });
      code = lazy.code;
      maps.push(lazy.map);
      if (!ssr) {
        const refresh = compiler.transformRefresh(code, {
          filename,
          ...refreshOptions,
          sourceMap: true
        });
        code = refresh.code;
        maps.push(refresh.map);
      }
      const jsx = compiler.transform(code, {
        filename,
        generate: ssr ? "ssr" : "dom",
        hydratable: true,
        dev: !ssr,
        sourceMap: true
      });
      maps.push(jsx.map);
      return { code: jsx.code, map: maps.join("\n") };
    }
  }
  throw new Error(`unknown corpus task ${task}`);
}

// --- Hashing and verdicts -----------------------------------------------------

function hash(text) {
  return crypto.createHash("sha256").update(text).digest("hex").slice(0, 10);
}

// One cell per task: `-` (does not apply), `E:<hash>` (the compiler threw;
// the hash covers the message), or `<code hash>[/<map hash>]`.
function cell(compiler, task, file, source) {
  if (!appliesTo(task, file, source)) return "-";
  let out;
  try {
    out = runTask(compiler, task, file, source);
  } catch (error) {
    return `E:${hash(String(error && error.message))}`;
  }
  const body = [out.code, out.css ?? "", out.meta ?? ""].join("\0");
  return out.map === undefined ? hash(body) : `${hash(body)}/${hash(out.map)}`;
}

// Babel verdicts for the JSX tasks, one character each:
//   =  identical output        ~  identical after the parity normalization
//   D  differs                 O  only the native compiler throws
//   B  only Babel throws       E  both throw          -  does not apply
let babelTools;
function loadBabel() {
  if (babelTools) return babelTools;
  const harness = require("../__tests__/parity/harness.js");
  const { createRequire } = require("module");
  const babelPkgDir = path.resolve(compilerDir, "../babel-plugin");
  const requireBabel = createRequire(path.join(babelPkgDir, "package.json"));
  babelTools = {
    babel: requireBabel("@babel/core"),
    plugin: requireBabel(babelPkgDir),
    normalize: harness.normalize
  };
  return babelTools;
}

function babelVerdict(compiler, task, file, source) {
  if (!appliesTo(task, file, source)) return "-";
  const { babel, plugin, normalize } = loadBabel();
  let native;
  let reference;
  try {
    native = compiler.transform(source, { filename: file, ...jsxTasks[task] }).code;
  } catch {
    native = null;
  }
  try {
    reference = babel.transformSync(source, {
      babelrc: false,
      configFile: false,
      // Dev output embeds `<file>:<line>:<col>` relative to Babel's cwd; the
      // native compiler prints `file` as given, so both see the same path.
      cwd: corpusDir,
      filename: path.join(corpusDir, file),
      plugins: [[plugin, jsxTasks[task]]],
      parserOpts: { plugins: file.endsWith("x") ? ["jsx", "typescript"] : ["typescript"] }
    }).code;
  } catch {
    reference = null;
  }
  if (native === null && reference === null) return "E";
  if (native === null) return "O";
  if (reference === null) return "B";
  if (native === reference) return "=";
  try {
    return normalize(native) === normalize(reference) ? "~" : "D";
  } catch {
    return "D";
  }
}

// --- Sources -----------------------------------------------------------------

function checkoutDir(source) {
  return path.join(cacheDir, `${source.name}@${source.rev.slice(0, 12)}`);
}

function git(cwd, ...args) {
  execFileSync("git", args, { cwd, stdio: ["ignore", "ignore", "inherit"] });
}

function fetchSource(source) {
  const dir = checkoutDir(source);
  if (fs.existsSync(path.join(dir, ".corpus-complete"))) return dir;
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(dir, { recursive: true });
  git(dir, "init", "-q");
  git(dir, "remote", "add", "origin", `https://github.com/${source.repo}.git`);
  git(dir, "fetch", "-q", "--depth=1", "--filter=blob:none", "origin", source.rev);
  const prefixes = source.include.filter(Boolean);
  if (prefixes.length) git(dir, "sparse-checkout", "set", "--cone", ...prefixes);
  git(dir, "-c", "advice.detachedHead=false", "checkout", "-q", source.rev);
  fs.writeFileSync(path.join(dir, ".corpus-complete"), source.rev);
  return dir;
}

function listFiles(source) {
  const dir = checkoutDir(source);
  const files = [];
  const walk = relative => {
    for (const entry of fs.readdirSync(path.join(dir, relative), { withFileTypes: true })) {
      const child = relative ? `${relative}/${entry.name}` : entry.name;
      if (entry.name.startsWith(".")) continue;
      if (entry.isDirectory()) {
        if (!SKIP_DIR.test(`${child}/`)) walk(child);
      } else if (
        (JSX_FILE.test(child) || SCRIPT_FILE.test(child)) &&
        !SKIP_FILE.test(child) &&
        source.include.some(prefix => child.startsWith(prefix))
      ) {
        files.push(child);
      }
    }
  };
  walk("");
  return files.sort();
}

function isFetched(source) {
  return fs.existsSync(path.join(checkoutDir(source), ".corpus-complete"));
}

// --- Ledger ------------------------------------------------------------------

function ledgerPath(source) {
  return path.join(ledgerDir, `${source.name}.json`);
}

function readLedger(source) {
  const file = ledgerPath(source);
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, "utf8")) : null;
}

function writeLedger(source, entries) {
  fs.mkdirSync(ledgerDir, { recursive: true });
  const ledger = {
    source: source.name,
    rev: source.rev,
    tasks: TASKS,
    babelTasks: Object.keys(jsxTasks),
    files: entries
  };
  fs.writeFileSync(ledgerPath(source), JSON.stringify(ledger, null, 1) + "\n");
}

// Entry for one file: "<cell> <cell> … | <babel verdicts>". Files that only
// a server-function task applies to and that have no directive are dropped.
function computeEntry(compiler, file, text, { babel }) {
  const cells = TASKS.map(task => cell(compiler, task, file, text));
  if (cells.every(value => value === "-")) return null;
  const verdicts = babel
    ? Object.keys(jsxTasks)
        .map(task => babelVerdict(compiler, task, file, text))
        .join("")
    : null;
  return { cells, verdicts };
}

function formatEntry({ cells, verdicts }) {
  return `${cells.join(" ")} | ${verdicts}`;
}

function parseEntry(line) {
  const [cells, verdicts] = line.split(" | ");
  return { cells: cells.split(" "), verdicts };
}

// Runs one source and compares with its ledger. With `babel: false` the Babel
// verdicts are carried over from the ledger instead of recomputed.
function runSource(compiler, source, { babel = true, filter } = {}) {
  const dir = checkoutDir(source);
  const ledger = readLedger(source);
  const previous = ledger && ledger.rev === source.rev ? ledger.files : {};
  const moves = [];
  const entries = {};
  for (const file of listFiles(source)) {
    if (filter && !file.includes(filter)) continue;
    const text = fs.readFileSync(path.join(dir, file), "utf8");
    const entry = computeEntry(compiler, file, text, { babel });
    if (!entry) continue;
    const before = previous[file] ? parseEntry(previous[file]) : null;
    if (!babel)
      entry.verdicts = before ? before.verdicts : "?".repeat(Object.keys(jsxTasks).length);
    entries[file] = formatEntry(entry);
    if (!before) {
      moves.push({ file, task: "*", before: "(new)", after: entries[file] });
      continue;
    }
    TASKS.forEach((task, index) => {
      if (before.cells[index] !== entry.cells[index]) {
        moves.push({ file, task, before: before.cells[index], after: entry.cells[index] });
      }
    });
    if (before.verdicts !== entry.verdicts) {
      moves.push({ file, task: "babel", before: before.verdicts, after: entry.verdicts });
    }
  }
  if (!filter) {
    for (const file of Object.keys(previous)) {
      if (!(file in entries))
        moves.push({ file, task: "*", before: previous[file], after: "(gone)" });
    }
  }
  return { entries, moves };
}

function summarize(entries) {
  const counts = { files: 0, cells: 0, errors: 0, verdicts: {} };
  for (const line of Object.values(entries)) {
    const { cells, verdicts } = parseEntry(line);
    counts.files++;
    for (const value of cells) {
      if (value === "-") continue;
      counts.cells++;
      if (value.startsWith("E:")) counts.errors++;
    }
    for (const char of verdicts) counts.verdicts[char] = (counts.verdicts[char] || 0) + 1;
  }
  return counts;
}

module.exports = {
  TASKS,
  jsxTasks,
  sources,
  cacheDir,
  checkoutDir,
  fetchSource,
  isFetched,
  listFiles,
  readLedger,
  writeLedger,
  runSource,
  runTask,
  babelVerdict,
  summarize,
  parseEntry
};
