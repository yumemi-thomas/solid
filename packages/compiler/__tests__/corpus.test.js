// Corpus gate: every real-world corpus file must compile to the outputs the
// ledger recorded (see corpus/README.md). Native outputs only; the Babel
// verdicts are checked by `node scripts/corpus.mjs run`, which CI also runs.
//
// The sources are fetched, not committed. Without them the suite is skipped,
// unless SOLID_CORPUS_REQUIRED is set.
//
// With SOLID_CORPUS_BOTH set, the ledger also runs under
// SOLID_COMPILER_PIPELINE=both: every `transform` the rebuild implements is
// compiled by the rebuild and by legacy, and any difference throws, which
// moves a ledger cell. The binding reads the variable once per process, so
// that run happens in a child process per source.

const { spawnSync } = require("child_process");
const path = require("path");
const corpus = require("../corpus/lib.js");
const compiler = require("..");

const fetched = corpus.sources.filter(corpus.isFetched);
const missing = corpus.sources.filter(source => !corpus.isFetched(source));

describe("real-world corpus ledger", () => {
  if (missing.length && process.env.SOLID_CORPUS_REQUIRED) {
    it("has every source fetched", () => {
      throw new Error(
        `corpus sources not fetched: ${missing.map(s => s.name).join(", ")}. ` +
          "Run `node scripts/corpus.mjs fetch` first."
      );
    });
  }
  if (!fetched.length) {
    it.skip("no corpus source fetched (run `node scripts/corpus.mjs fetch`)", () => {});
    return;
  }
  it.each(fetched.map(source => [source.name, source]))("%s", (_name, source) => {
    const { moves } = corpus.runSource(compiler, source, { babel: false });
    if (moves.length === 0) return;
    const shown = moves
      .slice(0, 20)
      .map(move => `  ${move.task} ${move.file}: ${move.before} -> ${move.after}`)
      .join("\n");
    throw new Error(
      `${moves.length} corpus output(s) moved:\n${shown}\n` +
        `Inspect: node scripts/corpus.mjs show ${source.name} <file> <task>\n` +
        "Accept an intended change: node scripts/corpus.mjs run --update"
    );
  });
});

describe.runIf(process.env.SOLID_CORPUS_BOTH)(
  "real-world corpus ledger, SOLID_COMPILER_PIPELINE=both",
  () => {
    if (missing.length && process.env.SOLID_CORPUS_REQUIRED) {
      it("has every source fetched", () => {
        throw new Error(`corpus sources not fetched: ${missing.map(s => s.name).join(", ")}.`);
      });
    }
    if (!fetched.length) {
      it.skip("no corpus source fetched (run `node scripts/corpus.mjs fetch`)", () => {});
      return;
    }
    const script = path.join(__dirname, "..", "scripts", "corpus.mjs");
    it.each(fetched.map(source => [source.name]))(
      "%s",
      name => {
        const child = spawnSync(process.execPath, [script, "run", "--no-babel", "--source", name], {
          env: { ...process.env, SOLID_COMPILER_PIPELINE: "both" },
          encoding: "utf8"
        });
        if (child.status !== 0) throw new Error(`${child.stdout}${child.stderr}`);
        expect(child.stdout).toMatch(/ 0 moved /);
      },
      120_000
    );
  }
);
