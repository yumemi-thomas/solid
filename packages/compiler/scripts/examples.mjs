// Builds every build script of the repository's examples (or the ones named) and reports
// failures. Needs a built binding (`pnpm run build`) and the workspace packages built
// (`pnpm build` at the root). The examples' builds write their usual (git-ignored) `dist/`
// directories.
//
//   node scripts/examples.mjs [<example> …]

import { spawnSync } from "child_process";
import { existsSync, readFileSync, readdirSync } from "fs";
import { join } from "path";
import { fileURLToPath } from "url";

const examples = fileURLToPath(new URL("../../../examples/", import.meta.url));
const picked = process.argv.slice(2);

// The builds each example's package.json declares; `rendering` has one per render mode.
function builds(dir) {
  const { scripts = {} } = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  return Object.keys(scripts).filter(name => name === "build" || name.endsWith(":build"));
}

const names = picked.length
  ? picked
  : readdirSync(examples).filter(name => existsSync(join(examples, name, "package.json")));
let failed = false;
for (const name of names) {
  const dir = join(examples, name);
  const results = builds(dir).map(script => {
    const child = spawnSync("pnpm", ["run", script], { cwd: dir, encoding: "utf8" });
    if (child.status !== 0) {
      failed = true;
      process.stdout.write(`${name} ${script} failed:\n${child.stdout}${child.stderr}\n`);
    }
    return `${script} ${child.status === 0 ? "ok" : "FAILED"}`;
  });
  console.log(`${name.padEnd(18)} ${results.join(", ")}`);
}
if (failed) process.exitCode = 1;
