// Corpus gate command line. See corpus/README.md.
//
//   node scripts/corpus.mjs fetch                       clone every source at its pinned commit
//   node scripts/corpus.mjs run [--update] [--no-babel] [--source <name>] [--filter <text>] [--jobs <n>]
//   node scripts/corpus.mjs show <source> <file> <task> print the native output (and Babel's for jsx/*)

import { spawn } from "child_process";
import { cpus } from "os";
import { createRequire } from "module";
import { fileURLToPath } from "url";

const require = createRequire(import.meta.url);
const corpus = require("../corpus/lib.js");
// Loaded lazily so `fetch` works before the native binding is built.
let loaded;
const compilerBinding = () => (loaded ??= require("../index.js"));

const [command, ...rest] = process.argv.slice(2);
const flag = name => rest.includes(`--${name}`);
const value = name => {
  const index = rest.indexOf(`--${name}`);
  return index === -1 ? undefined : rest[index + 1];
};

function selectedSources() {
  const name = value("source");
  const list = name ? corpus.sources.filter(source => source.name === name) : corpus.sources;
  if (name && list.length === 0) throw new Error(`no corpus source named ${name}`);
  return list;
}

function printMoves(moves, limit = 40) {
  for (const move of moves.slice(0, limit)) {
    console.log(`  ${move.task.padEnd(22)} ${move.file}\n    ${move.before} -> ${move.after}`);
  }
  if (moves.length > limit) console.log(`  … ${moves.length - limit} more`);
}

if (command === "fetch") {
  for (const source of selectedSources()) {
    process.stdout.write(`${source.name} … `);
    corpus.fetchSource(source);
    console.log(`${corpus.listFiles(source).length} files`);
  }
} else if (command === "run" && !value("source") && Number(value("jobs") ?? cpus().length) > 1) {
  // One child process per source; the Babel verdicts dominate the run time.
  const jobs = Number(value("jobs") ?? cpus().length);
  const forwarded = rest.filter((arg, index) => arg !== "--jobs" && rest[index - 1] !== "--jobs");
  const queue = [...corpus.sources];
  const outputs = new Map();
  let failed = false;
  const worker = async () => {
    for (let source = queue.shift(); source; source = queue.shift()) {
      const args = [fileURLToPath(import.meta.url), "run", "--source", source.name, ...forwarded];
      const child = spawn(process.execPath, args, { stdio: ["ignore", "pipe", "inherit"] });
      let text = "";
      child.stdout.on("data", chunk => (text += chunk));
      const code = await new Promise(resolve => child.on("close", resolve));
      outputs.set(source.name, text);
      if (code !== 0) failed = true;
    }
  };
  await Promise.all(Array.from({ length: Math.min(jobs, queue.length) }, worker));
  for (const source of corpus.sources) process.stdout.write(outputs.get(source.name) ?? "");
  if (failed) process.exitCode = 1;
} else if (command === "run") {
  const update = flag("update");
  const babel = !flag("no-babel");
  let failed = false;
  for (const source of selectedSources()) {
    if (!corpus.isFetched(source)) {
      console.log(`${source.name}: not fetched (run \`node scripts/corpus.mjs fetch\`)`);
      failed = true;
      continue;
    }
    const started = Date.now();
    const { entries, moves } = corpus.runSource(compilerBinding(), source, {
      babel,
      filter: value("filter")
    });
    const stats = corpus.summarize(entries);
    const verdicts = Object.entries(stats.verdicts)
      .sort()
      .map(([key, count]) => `${key}:${count}`)
      .join(" ");
    console.log(
      `${source.name}: ${stats.files} files, ${stats.cells} outputs, ${stats.errors} errors, ` +
        `babel ${verdicts} — ${moves.length} moved (${((Date.now() - started) / 1000).toFixed(1)}s)`
    );
    if (update && !value("filter")) {
      corpus.writeLedger(source, entries);
    } else if (moves.length) {
      failed = true;
      printMoves(moves);
    }
  }
  if (failed && !update) process.exitCode = 1;
} else if (command === "show") {
  const [name, file, task] = rest;
  const source = corpus.sources.find(entry => entry.name === name);
  if (!source || !file || !task) throw new Error("usage: show <source> <file> <task>");
  const fs = require("fs");
  const path = require("path");
  const text = fs.readFileSync(path.join(corpus.checkoutDir(source), file), "utf8");
  const out = corpus.runTask(compilerBinding(), task, file, text);
  console.log(`--- native ${task}\n${out.code}`);
  if (task in corpus.jsxTasks) {
    console.log(`--- babel verdict: ${corpus.babelVerdict(compilerBinding(), task, file, text)}`);
  }
} else {
  console.log("usage: node scripts/corpus.mjs fetch | run [--update] [--no-babel] | show");
  process.exitCode = 2;
}
