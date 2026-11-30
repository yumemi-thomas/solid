// Builds the repository's examples with the default `transform` (SOLID_COMPILER_PIPELINE=new:
// the rebuild, legacy for the modules it refuses) and prints, per example, how many modules the
// rebuild compiled and how many fell back (SOLID_COMPILER_STATS). `--pipeline both` still checks
// each module against legacy, until the first intended output change makes it fail. Needs a built binding (`pnpm run build`) and
// the workspace packages built (`pnpm build` at the root). The examples' builds write their
// usual (git-ignored) `dist/` directories.
//
//   node scripts/examples-both.mjs [--pipeline new|both] [<example> …]

import { spawnSync } from "child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { fileURLToPath } from "url";

const examples = fileURLToPath(new URL("../../../examples/", import.meta.url));
const args = process.argv.slice(2);
const pipelineAt = args.indexOf("--pipeline");
const pipeline = pipelineAt === -1 ? "new" : args[pipelineAt + 1];
const picked = args.filter((arg, index) => index !== pipelineAt && index !== pipelineAt + 1);

// The builds each example's package.json declares; `rendering` has one per render mode.
function builds(dir) {
  const { scripts = {} } = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  return Object.keys(scripts).filter(name => name === "build" || name.endsWith(":build"));
}

const names = picked.length
  ? picked
  : readdirSync(examples).filter(name => existsSync(join(examples, name, "package.json")));
const statsDir = mkdtempSync(join(tmpdir(), "solid-examples-stats-"));
const total = {};
let failed = false;
try {
  for (const name of names) {
    const dir = join(examples, name);
    const stats = join(statsDir, `${name}.jsonl`);
    const env = { ...process.env, SOLID_COMPILER_PIPELINE: pipeline, SOLID_COMPILER_STATS: stats };
    const results = builds(dir).map(script => {
      const child = spawnSync("pnpm", ["run", script], { cwd: dir, env, encoding: "utf8" });
      if (child.status !== 0) {
        failed = true;
        process.stdout.write(`${name} ${script} failed:\n${child.stdout}${child.stderr}\n`);
      }
      return `${script} ${child.status === 0 ? "ok" : "FAILED"}`;
    });
    const modes = {};
    const lines = existsSync(stats) ? readFileSync(stats, "utf8").trim().split("\n") : [];
    for (const line of lines.filter(Boolean)) {
      for (const [mode, { rebuilt, fallback }] of Object.entries(JSON.parse(line).modes)) {
        for (const counts of [(modes[mode] ??= [0, 0]), (total[mode] ??= [0, 0])]) {
          counts[0] += rebuilt;
          counts[1] += fallback;
        }
      }
    }
    const shown = Object.entries(modes).map(([mode, [r, f]]) => `${mode} ${r}/${f}`);
    console.log(`${name.padEnd(18)} ${results.join(", ")}; rebuilt/fallback: ${shown.join(", ")}`);
  }
} finally {
  rmSync(statsDir, { recursive: true, force: true });
}
const shown = Object.entries(total).map(([mode, [r, f]]) => `${mode} ${r}/${f}`);
console.log(`total rebuilt/fallback: ${shown.join(", ")}`);
if (failed) process.exitCode = 1;
