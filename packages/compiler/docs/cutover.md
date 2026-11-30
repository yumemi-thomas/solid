# Cutover: `transform` on the rebuild

This is the plan for making the rebuilt pipeline the default for `transform`. Legacy stays in the
tree as the fallback for the modules the rebuild refuses. It covers what changes, the gates to
pass first, how refusals are counted and how many are acceptable, the rollback switch, and the
refusals left, by reason.

**Line numbers.** Unless a citation names another commit, line numbers in `solid_plan`,
`solid_emit_dom` and `solid_emit_ssr` (except `hoist.rs`) are for `origin/rebuild-lane3-refusals`
(cf9ffd42c). `rebuild-11-tsrx-lower` has not touched those files since lane 3 branched from it
(753755156), so the numbers hold after the merge. Everything else is cited at
`rebuild-11-tsrx-lower` (c54037103). Citations of `src/legacy.rs` and `src/options.rs` are for
`origin/rebuild-lane2-host` (1a590ec5e).

## 1. Preconditions

Merge these two branches into the rebuild line first:

1. `rebuild-lane3-refusals` (cf9ffd42c). It ports hydratable dynamic output, the textarea default
   values, roots the output drops, a `<Show>` callback parameter read as a component prop, and
   SSR's `this` capture around a lowered `<Show>`. It also adds the `jsx/dynamic-hydratable`,
   `jsx/dynamic-hydratable-dev` and `jsx/dynamic/dev` tasks
   (`crates/solid_diff/src/tasks.rs:202-214` on that branch).
2. `rebuild-lane2-host` (1a590ec5e). It moves the napi option and result types into the host
   (`src/options.rs`), puts legacy behind `src/legacy.rs`, and removes legacy's `node` feature and
   its napi dependency. Its second commit builds the WASI binding on Rust 1.100 with emnapi 2.
   The CI matrix still pins the WASI toolchain to 1.99.1
   (`.github/workflows/compiler-binaries.yml:55`, applied through `RUSTUP_TOOLCHAIN` at
   `:92-94`). A maintainer has to lift that pin in a separate workflow change. This plan does
   not edit `.github`.

Then run every gate in §3 on the merged head before the flip commit, and run them again with the
flip applied.

## 2. What changes

### 2.1 Routing

| Export | Today (`SOLID_COMPILER_PIPELINE` unset) | After the flip |
| --- | --- | --- |
| `transform` | legacy (`src/exports.rs:248`: `chosen_pipeline().unwrap_or(Pipeline::Legacy)`) | the rebuild. A refusal falls back to legacy (`src/exports.rs:252-256`) |
| `transformLazy`, `transformRefresh`, `transformSourceNames`, `transformDirectives` | the rebuild (`route`, `src/exports.rs:43-45, 48-74`) | unchanged |
| `projectTsrxForTypecheck` | legacy's frontend and projection, then `solid_tsrx_typecheck` (`src/typecheck.rs:50`) | unchanged. It moves off legacy in `legacy-removal.md` step 4 |
| `*Async` wrappers (`index.js:29, 84, 101, 118, 135`) | call the sync export | unchanged |

The flip commit changes one line. `transform` takes `pipeline()`, the default every other ported
export already uses (`src/exports.rs:43-45`), in place of its own `unwrap_or(Pipeline::Legacy)`.
On the lane 2 host that line is `src/exports.rs:196`. The fallback path stays as it is:
`rebuilt::transform_or_reason` returns `Err(reason)` and the host calls `legacy::transform`.

`SOLID_COMPILER_PIPELINE` keeps its three values, with new meanings for `transform`:

- unset or `new`: the rebuild, with legacy compiling the modules it refuses;
- `legacy`: legacy for every module (the rollback switch, §5);
- `both`: both compilers, and an error if any module the rebuild compiles differs from legacy
  (`checked`, `src/exports.rs:77-100`).

### 2.2 The same commit also updates

- The module docs and comments that say `transform` defaults to legacy: `src/exports.rs:1-9` and
  `:244-245`, `src/rebuilt.rs:148-151`, `DESIGN.md:879-887` (Hosts), `corpus/README.md:30-33`,
  `docs/archive/legacy-universal-inventory.md:801`.
- `__tests__/pipeline-routing.test.js`. The routing cases still hold, because unset, `legacy`,
  `new` and `both` all return the same results (`:81-83`). The stats case does not: "prints …
  nothing when unset or on legacy" (`:122-128`) spawns with no pipeline and expects no report, but
  unset now means `new`, and `new` reports. That assertion has to spawn `"legacy"`.
- A changeset for `@solidjs/compiler`. Output does not change, but the default code path does,
  and the changeset should name the rollback variable.

### 2.3 What moves without a code change

- **Benchmarks.** `benches/compile.rs:18-22` calls the host exports, so the `transform` benchmarks
  measure the rebuild (and its fallbacks) once the default flips. CodSpeed will show a step on the
  flip commit. Before flipping, compare the two pipelines directly (§3, gate 12). The last
  measurements were close: jsx/dom 247.87 ms on the rebuild vs 249.06 ms on legacy, and jsx/ssr
  266.28 vs 265.27 (S6 commit message, best of 5).
- **WASI.** `src/stats.rs` ignores `SOLID_COMPILER_STATS` on WASI (`:37-39`), but the pipeline
  variable is read through `std::env::var` (`src/exports.rs:30-40`). The napi-rs WASI loader
  normally passes `process.env` to WASI. Gate 9 checks that the `legacy` switch works on the
  WASI binding. If it does not, the rollback for WASI users is to pin the previous release.

### 2.4 What does not change

Every output. The flip is a routing change, and every gate below requires byte-identical results
against legacy. Intended output changes come after the cutover, one per commit
(`simplification.md`), and only once the harness compares against a snapshot instead of legacy
(`legacy-removal.md` steps 1-2). Until then, a module the rebuild compiles must equal what legacy
writes.

## 3. Gates

Run each gate in `packages/compiler` unless the command says otherwise. The expected values are
the last measured ones, with the commit that measured them. A gate passes when it meets the
condition in the "pass" column, not when it reproduces an exact count. Counts grow as inputs are
added.

| # | Gate | Command | Pass |
| --- | --- | --- | --- |
| 1 | Differential harness | `cargo run -p solid_diff --release` | `… 0 differences`, exit 0. Last run: 5602 inputs × 81 tasks, 343,450 comparisons (c54037103). Lane 3 adds 3 tasks. |
| 2 | Facts | `cargo run -p solid_diff --release -- --facts` | exit 0: classification 0 disagreed and 0 unanswered (279,047 questions); rewritten nodes 0 disagreed (7,892 answered by the plan); static values 0 disagreed and 0 unanswered; hoisted props 0 disagreed and 0 unanswered |
| 3 | Error parity | `cargo run -p solid_diff --release -- --errors` | `0 different`, exit 0 |
| 4 | Legacy unchanged by the merges | on the pre-merge head: `cargo run -p solid_diff --release -- --record target/pre-cutover.snap`; on the merged head, in the same worktree: `-- --against target/pre-cutover.snap` | no outcome moved for an input and task both snapshots hold; every moved outcome is `[*]` (absent on one side), in a task the merges added. Record both snapshots in the same worktree, because source-name and server-function outcomes hash the absolute path (S6 commit message; `src/snapshot.rs:39-56` keys by `input.path.display()`), and record the pre-merge one with the merged head's `crates/solid_diff/probes` copied in, so a probe the merges added or changed does not show as moved |
| 5 | Coverage | `cargo run -p solid_diff --release -- --coverage --why` | Paste the table and the five fallback lists (`src/main.rs:355-361`) into §4.3. The pass conditions are in §4.2. |
| 6 | Fuzz gate | `cargo test -p solid_fuzz --release` | passes with `KNOWN` empty (`crates/solid_fuzz/tests/short.rs:12`; seed 0x5eed, 2,000 iterations, gate tasks incl. `jsx/dynamic-hydratable`) |
| 7 | Long fuzz | `cargo run -p solid_fuzz --release -- --seed <s> --iterations 100000 --all-tasks` for s in 0x1, 0x2, 0x3, 0x4, 0x5eed, 0x7, 0xc, 0x10, 0x12, 0x13, 0xbeef | exit 0, nothing written to `target/solid-fuzz`. These are the seeds that found the last findings (lane 3 commit messages). |
| 8 | Rust tests and lint | `pnpm run test:rust` (three `cargo test` runs: `package.json` `test:rust`), `cargo clippy --workspace --all-targets -- -D warnings` | all pass, clippy clean. Last counts: 167 / 132 / 177 (S6) |
| 9 | vitest, native and WASI | `pnpm run build && pnpm exec vitest run` (a release binding, as CI tests: on a debug one the corpus ledger suite exceeds vitest's 5 s timeout); then build WASI as CI does, on the toolchain `rust-toolchain.toml` names (lane 2 host) (`.github/workflows/compiler-binaries.yml:86-94, 111-117`) and run `NODE_NO_WARNINGS=1 SOLID_COMPILER_TEST_WASI=1 pnpm exec vitest run --exclude '**/binding-loader.test.js'`; repeat both with `SOLID_COMPILER_PIPELINE=both` (on WASI with `--testTimeout 120000`: compiling every corpus file twice exceeds 5 s) and, on WASI, once with `SOLID_COMPILER_PIPELINE=legacy`. The WASI build rewrites `index.js`: restore the committed one before the tests | all pass. Last: 7,459 native; 7,467 under `both` with `SOLID_CORPUS_BOTH=1` (S2) |
| 10 | Corpus ledger | `node scripts/corpus.mjs fetch`; then `node scripts/corpus.mjs run` (Babel verdicts included) unset, with `SOLID_COMPILER_PIPELINE=new` and with `=both`; `SOLID_CORPUS_BOTH=1 SOLID_CORPUS_REQUIRED=1 pnpm exec vitest run __tests__/corpus.test.js` | `0 moved` under every pipeline (8 sources, 39,072 outputs at 1c94d3c63) |
| 11 | Corpus refusal rate | `SOLID_COMPILER_PIPELINE=new SOLID_COMPILER_STATS=1 node scripts/corpus.mjs run --no-babel --jobs 1` | per mode, within §4.2. The report goes to stderr when the process exits (`src/stats.rs:1-9`). Last: dom 3540/2, dom-hydratable 10622/4, ssr 3538/4, ssr-hydratable 7076/8, universal 3541/1, dynamic 3540/2 (2f698bf24 and the dynamic slice) |
| 12 | Speed | `cargo run -p solid_diff --release -- --bench --task jsx/dom`, the same for `jsx/ssr`, `jsx/universal`, `jsx/dynamic`; `SOLID_COMPILER_PIPELINE=legacy cargo bench --bench compile` vs `SOLID_COMPILER_PIPELINE=new cargo bench --bench compile` | the rebuild is no slower than legacy on the inputs it compiles (`no-perf-regression`: measure, and fix any slowdown) |
| 13 | Runtime suites under `both` | after `pnpm build` at the root (the suites import the built workspace packages), from the repo root: `SOLID_COMPILER_PIPELINE=both pnpm --filter solid-js test`, `… --filter @solidjs/element test`, `… --filter @solidjs/web test` (client, server and hydrate configs: `packages/web/package.json:367`), and `SOLID_COMPILER_PIPELINE=both LOWER_SHOW=1 pnpm --filter @solidjs/web exec vitest run` | no mismatch error, and the same pass counts as under `legacy`. Last: solid 942/942, element 11/11, web client 2,043 (+6 expected failures), hydrate 818, server 2,262 (+1 timing flake in `server-trace.spec.tsx` that also fails on legacy) (1c94d3c63). These suites resolve the workspace compiler (`pnpm-workspace.yaml:19-22`). |
| 14 | Examples | `node scripts/examples-both.mjs` (needs `pnpm run build` here and `pnpm build` at the root) | every build `ok`, 0 mismatches, 0 fallbacks. Last: 14 examples, 16 builds; dom-hydratable 114/0, ssr-hydratable 114/0, dom 20/0 (dcac95142) |
| 15 | Routing | `pnpm exec vitest run __tests__/pipeline-routing.test.js` after the flip | passes with the change from §2.2 |

Gates 1-14 run on the merged head before the flip. After the flip commit, rerun gates 9, 10, 13,
14 and 15 with the variable unset. Unset now means the rebuild, so those runs show the default
path.

## 4. Refusals

### 4.1 How refusals are counted

- **The unit is a module.** `solid_plan::Unsupported` is "the first construct met that it does
  not implement yet" (`crates/solid_plan/src/lib.rs:69-81`). A module that would refuse for two
  reasons is counted once, under the first one met.
- **A compile error is not a refusal.** When the rebuild reports a parse error or a compile error
  (removed 1.x attribute, invalid markup, fragment child), it counts as rebuilt. Only
  `Transformed::Unsupported` and the host's option refusals count as fallbacks
  (`__tests__/pipeline-routing.test.js:105-115` expects the parse error under `dom: rebuilt`).
- **In the host** (`SOLID_COMPILER_STATS`, `src/stats.rs`): each process counts per generate mode
  (`dom`, `dom-hydratable`, `ssr`, `ssr-hydratable`, `universal`, `dynamic`; `mode` at `:53-66`)
  and per (mode, reason). It writes the totals when it exits: to stderr for `1`, otherwise as one
  JSON line appended to the named file, `{"modes":{…:{"rebuilt","fallback"}},"refusals":[{"mode","reason","count"}]}`.
  This is the count for real builds: the corpus (gate 11) and the examples (gate 14).
- **In the harness** (`solid-diff --coverage`, `crates/solid_diff/src/main.rs:339-388`): per task,
  the inputs the rebuild compiled, split into with templates, components only, or neither, and
  the first refusal reason for `jsx/dom`, `jsx/ssr`, `jsx/ssr/hoist-props-off`, `jsx/universal` and
  `jsx/dynamic`. Its inputs include the 318 probes in `crates/solid_diff/probes`, many written to
  hit a refusal, so its rate overstates what real code hits.

### 4.2 Acceptable rate at the flip

| Measure | Acceptable |
| --- | --- |
| Corpus transform calls per mode that fall back (gate 11) | ≤ 0.25 % per mode. The last measurement is 0.03-0.11 %, with ssr-hydratable highest at 8 of 7,084. |
| Example modules that fall back (gate 14) | 0 |
| Refusals of class G, internal invariants (§6.7), anywhere: corpus, examples, solid-diff, fuzz | 0. One of these is a rebuild bug, not a gap. |
| A corpus or example fallback whose reason is not listed in §6 | 0 (a new reason needs a row first) |
| solid-diff coverage per JSX task | not lower than the last recorded value (§4.3). This is a no-regression check, not a rate. |

This is a fallback rate, not an error rate. A refused module still compiles to legacy's output, so
the rate measures how much legacy is still needed, not user impact. Before legacy can go, the
rate must reach 0 (`legacy-removal.md` §1).

### 4.3 Last measured coverage

The last measured coverage comes from commit messages, because these docs were written without
running the harness. Replace this section with gate 5's output on the merged head.

| Task | Rebuilt / applicable inputs | Measured at |
| --- | --- | --- |
| jsx/dom | 4,711 / 4,819 | lane 3, 565d195ef |
| jsx/ssr | 4,695 / 4,819 | lane 3, daa6e6112 |
| jsx/universal | 4,716 / 4,819 | lane 3, 80a090ddb |
| jsx/dynamic | 4,711 / 4,819 | lane 3, 565d195ef |
| jsx/dynamic-hydratable | 4,719 / 4,826 | lane 3, 0d4ef72ea |
| jsx/dynamic-hydratable-dev | 4,727 / 4,826 | lane 3, 0d4ef72ea |
| jsx/dynamic/dev | 0 (all `dynamic option`) | lane 3, 0d4ef72ea |
| TSRX with a source map (77 TSRX inputs) | dom and dynamic 56 compiled + 19 errors; universal 58 + 17; ssr and ssr-hydratable 43 + 19; ssr/hoist-props-off 56 + 19 | rebuild-11, c54037103 |

Lane 3 branched before S2 (f475a3b1e), which added 13 inputs to every JSX task (TSRX frontend
errors and the lazy-destructuring inputs). The merged head should therefore show about 4,724
rebuilt inputs for jsx/dom, 4,708 for jsx/ssr, 4,729 for jsx/universal and 4,724 for jsx/dynamic,
out of about 4,826. That leaves roughly 100 fallbacks per JSX task. About 58 of them are TSRX
inputs refused without a source map (`TSRX without a source map`). The corpus ledger holds no
`.tsrx` file (`corpus/lib.js:21`, `JSX_FILE = /\.[jt]sx$/`), so none of those reach gate 11.

## 5. Rollback

- **Switch:** `SOLID_COMPILER_PIPELINE=legacy`. Set it in the environment of the process that loads
  the binding: the Vite dev server or build, a test runner, or a bundler worker. Workers inherit
  the environment. The binding reads the variable once per process (`OnceLock`,
  `src/exports.rs:30-40`), so changing it requires a restart. It sends `transform` and the four
  ported passes to legacy, because `route` reads the same variable (`src/exports.rs:43-74`).
- **Diagnose before rolling back:** `SOLID_COMPILER_PIPELINE=both` fails with
  `transform: the rebuilt pipeline's output differs from legacy for <file>`
  (`src/exports.rs:94-97`), which names the file. `solid-diff --try <file>` prints legacy's
  output and the rebuild's verdict for each DOM task (`crates/solid_diff/src/main.rs:63-116`), and
  `--task jsx/ssr` (or another mode) picks the mode. A reproduction becomes a probe in
  `crates/solid_diff/probes/`.
- **Code rollback:** revert the flip commit. The rest of the cutover is docs and one test line.
- **How long the switch stays:** at least one minor release after the flip, and until §4.2's
  fallback rate reaches 0. `legacy-removal.md` removes it.

## 6. Remaining refusals by reason

71 reasons remain after the two merges. 69 are in the crates and two are host option refusals.
One of the 69, `TSRX syntax`, can fire only in a build without the `tsrx` feature, which is never
shipped. That leaves 70 reachable in the published binary. The merges change three: lane 3
removes `SSR this capture around a Show` and `SSR textarea value and children`, and adds
`Show callback with a marked body`. The reasons are grouped by what they are. Where a reason
guards a legacy bug, the last column says what legacy writes and, if one exists, which issue
draft describes it (`issue-drafts/07-…`, `08-…`, `09-…` and `10-…` in the main checkout,
outside the package).

### 6.1 A. Options and configuration (4)

| Reason | Where | What |
| --- | --- | --- |
| `generate mode` | `src/rebuilt.rs:182` | a `generate` other than dom/ssr/universal/dynamic. Legacy owns the error: it parses first, honors `requireImportSource`, then reports `UNSUPPORTED_GENERATE` (`crates/solid_legacy/src/node_adapter.rs:63-71, 167-194`) |
| `dynamic option` | `src/rebuilt.rs:229-231` (lane 3: `dev && !hydratable`) | dynamic dev output without hydration: legacy's dynamic DOM half writes no stateful-property checks there (`DESIGN.md`, Dynamic mode) |
| `file extension` | `crates/solid_compile/src/lib.rs:367-369` | a filename `solid_syntax::source_type` rejects. Legacy owns the message |
| `TSRX syntax` | `crates/solid_compile/src/lib.rs:362-364` | a host built without the `tsrx` feature (not shipped) |

### 6.2 B. TSRX (3)

| Reason | Where | Guards |
| --- | --- | --- |
| `TSRX without a source map` | `crates/solid_compile/src/lib.rs:385-390` | **issue 10**. Without a source map, legacy clears every span (`solid_legacy/src/compiler.rs:363-366`), which drops `/*@static*/` markers and comments and puts dev `loc` and error positions at `1:1`. Refused before the frontend runs; legacy reports the frontend's errors (the check that ran first was removed at the cutover, see Done) |
| `TSRX built-in shadowed at offset 0` | `crates/solid_compile/src/lib.rs:393-398`; `solid_syntax/src/tsrx.rs:69-114` | **issue 09**. Legacy keys shadowing by span start, and every generated tag sits at 0, so one shadowed tag shadows them all: a bare `For`/`Switch` that is never imported, which throws a ReferenceError |
| `SSR hoisted props of components sharing a span start` | `crates/solid_passes/src/jsx/ssr.rs:143-150` (c54037103) | the same root cause as 09: legacy finds props sites by span start, and generated TSRX components share offset 0, so their temps and captures mix |

### 6.3 C. Guards for legacy bugs (15)

| Reason | Where | What legacy writes |
| --- | --- | --- |
| `this in a fragment class arrow` | `solid_plan/src/build.rs:346-354` | **issue 07**. `_self$` is read and never declared, or is declared in a later, unrelated method (ReferenceError) |
| `SSR setup a function body takes` | `solid_emit_ssr/src/lower.rs:182-184`, `solid_plan/src/order.rs:924-948` | **issue 08**. A later declarator's function body takes the statement root's `var _v$`, and the root reads undeclared temps (ReferenceError in `renderToString`) |
| `SSR setup another root may take` | `solid_emit_ssr/src/lower.rs:185-189` | **issue 08**, the getter or thunk form: a component's getter or another root's thunk in the same statement takes the temps |
| `DOM marker never declared` | `solid_emit_dom/src/lower.rs:198-202, 242, 492, 680-690` | a claimed marker no node takes is left undeclared, and its name goes to the next node walked, possibly in another root. Found by fuzzing |
| `SSR nested ref dropped` | `solid_emit_ssr/src/lib.rs:611-615` | a template of one part that escaping leaves as an element is written as its name before its temps are placed, which drops the ref |
| `SSR hoisted ref with a shadowed Array` | `solid_passes/src/jsx/ssr.rs:55-64` (c54037103) | the hoisted ref method's `Array.isArray` reads a module binding named `Array` |
| `SSR hoisted props with a shadowed undefined` | `solid_passes/src/jsx/ssr.rs:65-72` (c54037103) | the `undefined` a spread call or option writes is taken for a module binding named `undefined` |
| `built-in the transform may see as shadowed` | `solid_plan/src/component.rs:115-121`; `solid_semantic/src/shadowing.rs:7-12, 72-101` | legacy's scan registers type-only imports (`import type { Show }` makes `<Show>` bare, and it is erased) and does not register enums or namespaces |
| `this as a ref or handler` | `solid_plan/src/build.rs:1533-1546`, `component.rs:248-250` | legacy's pre-pass writes `_self$` for a bare `this` and then reads it as a binding (a ref target) |
| `this captured in a generated function` | `solid_plan/src/order.rs:813-822` | a capture that legacy places at the top of a generated function, which has no source node |
| `this captured at the end of a class method list` | `solid_plan/src/order.rs:1228-1236` | legacy places a class method's capture only after a statement, so a capture made by the last one is not placed in that method |
| `SSR one child without a memo` | `solid_emit_ssr/src/component.rs:64-77` | without a memo helper, the getter of one wrapped dynamic child takes the body of any call whose first argument is a function, which changes what the child evaluates |
| `option with several values` | `solid_plan/src/build.rs:898-905` | of several `value` or `selected` attributes, legacy reads one as written and another as the value |
| `optional member ref` | `solid_plan/src/build.rs:1826-1829` | `ref={a?.b}`: legacy has no assignment for it and fails |
| `module declaration outside the module top` | `solid_plan/src/build.rs:2343-2350`, `precheck.rs:190-196` | not JavaScript, but oxc parses it. Legacy reads an import's bindings as locals and walks an export's declaration as a statement |

### 6.4 D. Legacy walk order the traversal does not replay (11)

All of these disappear when numbering follows source order (`simplification.md` step 26), except
`binding the transform may not see`, which goes when static values follow scope (step 23).
Batch 5 (C2, C4) removed the order.rs ones and `this as a nested root's own tag`; `JSX in a
copied expression` is now the plan's (an `<option>`'s value, `selected` or sole text with JSX,
which the server reads twice). `rebuild-21-zero-refusals` removed the four plan guards (C5a-d)
and `fragment inside a condition branch`; of this table only `JSX in a copied expression` is
left (`docs/legacy-removal.md`).

| Reason | Where |
| --- | --- |
| `JSX in a declaration pattern` | `solid_plan/src/build.rs:181-186` |
| `JSX in a class property key` | `solid_plan/src/build.rs:2359-2372`, `precheck.rs:225` |
| `JSX in a class property arrow` | `solid_plan/src/build.rs:2402-2407` |
| `JSX in a class inside a root` | `solid_plan/src/build.rs:2431-2434` |
| `function in a computed method key` | `solid_plan/src/order.rs:1682-1687` |
| `a root whose value is a root as written` | `solid_plan/src/order.rs:996-1015` |
| `JSX in a copied expression` | `solid_plan/src/order.rs:1077-1081` |
| `JSX in a generated declaration` | `solid_plan/src/order.rs:1415-1419` (DOM only; SSR lowers it in place) |
| `JSX dropped from the output` | `solid_plan/src/order.rs:399-404` (a root an expression in the shape still holds, but no walk reaches) |
| `binding the transform may not see` | `solid_plan/src/build.rs:1833-1877`; `solid_semantic/src/bindings.rs:24-28` (a `var` in a TypeScript namespace body; a declarator before a later JSX declarator with setup) |
| `this as a nested root's own tag` | `solid_plan/src/show.rs:490-499` (universal: a callback body lowered inline would capture its own `this` tag) |

### 6.5 E. Constructs not ported (25)

| Reason | Where |
| --- | --- |
| `lone surrogate` | `solid_plan/src/build.rs:574, 691, 924, 1000, 1056, 1084, 1478`; `component.rs:187` (a string literal oxc cannot give as `&str`) |
| `JSX attribute value` | `solid_plan/src/build.rs:737, 946, 1129`; `component.rs:233`; `precheck.rs:92` (an element or fragment as an attribute value: legacy raises its "not implemented yet" error, which the rebuild does not reproduce) |
| `empty spread prop` | `solid_plan/src/build.rs:1087-1090` |
| `empty component prop` | `solid_plan/src/component.rs:195-198` |
| `JSX in a ref` | `solid_plan/src/build.rs:1549-1555`, `component.rs:210` |
| `JSX in an object attribute` | `solid_plan/src/build.rs:1643, 1777` |
| `object method attribute` | `solid_plan/src/build.rs:1667` |
| `folded object handler` | `solid_plan/src/build.rs:1528-1532` |
| `dynamic class combination` | `solid_emit_dom/src/attrs.rs:1221` |
| `fragment in a condition test` | `solid_plan/src/build.rs:1322-1327` |
| `fragment inside a condition branch` | `solid_plan/src/build.rs:1350-1355` |
| `JSX in a fragment of a condition branch` | `solid_plan/src/build.rs:1430-1436` |
| `callee of a fragment child in a condition branch` | `solid_plan/src/build.rs:1452-1457` |
| `fragment of a called arrow` | `solid_plan/src/component.rs:349-354` |
| `coverage pragma` | `solid_plan/src/component.rs:445-454`, `precheck.rs:110` (moving the comment onto a children getter is not implemented) |
| `foreign child` | `solid_emit_dom/src/lower.rs:484`, `universal.rs:685` |
| `SSR foreign element` | `solid_emit_ssr/src/lower.rs:555`, `spread.rs:327` |
| `textarea value` | `solid_emit_dom/src/attrs.rs:931`, `lib.rs:832` (a bare or boolean default value) |
| `SSR textarea boolean value` | `solid_emit_ssr/src/lower.rs:611-615` |
| `SSR boolean child property` | `solid_emit_ssr/src/lower.rs:651-653` |
| `SSR hydratable textContent` | `solid_emit_ssr/src/lower.rs:660-663` (a condition: `value \|\| " "` would be a condition of its own) |
| `SSR function hole in a select` | `solid_emit_ssr/src/lower.rs:748-752` |
| `SSR folded select value` | `solid_emit_ssr/src/attrs.rs:93-102` |
| `SSR children object` | `solid_emit_ssr/src/attrs.rs:359-362` |
| `SSR object key without text` | `solid_emit_ssr/src/attrs.rs:435-444` |

### 6.6 F. `<Show>` lowering (9)

| Reason | Where |
| --- | --- |
| `Show JSX fallback attribute` | `solid_plan/src/show.rs:244-246` |
| `static marker on a Show` | `solid_plan/src/show.rs:250-253` |
| `Show callback reading its parameter bare` | `solid_plan/src/show.rs:290-296` (anywhere but as a component prop's whole value, lane 3) |
| `Show callback with a static when` | `solid_plan/src/show.rs:297-299` |
| `Show callback with a marked when` | `solid_plan/src/show.rs:300-306` |
| `Show callback with a marked body` | `solid_plan/src/show.rs:307-314` (lane 3) |
| `Show callback reading when's shape` | `solid_plan/src/show.rs:315-319` |
| `Show callback` | `solid_plan/src/show.rs:489-490` (no callback body) |
| `Show in an unexpected position` | `solid_plan/src/build.rs:295`, `show.rs:384, 463`, `component.rs:342` |

### 6.7 G. Internal invariants (4: must never fire)

| Reason | Where |
| --- | --- |
| `output shape mismatch` | `solid_plan/src/order.rs:269, 1073, 1158` (an emitter's `Shape` disagrees with its builder: `shape.rs` and `build.rs` out of step) |
| `unplanned root` | `solid_plan/src/order.rs:858-860` |
| `unclassified expression` | `solid_plan/src/build.rs:1466`, `show.rs:248` |
| `this capture left unplaced` | `solid_plan/src/order.rs:397-399` |

### 6.8 Summary

| Class | Reasons | Before legacy can go |
| --- | --- | --- |
| A. options | 4 | port the `generate` error and the extension message; `dynamic option` becomes an output change (`simplification.md` step 19); `TSRX syntax` goes with the non-`tsrx` build |
| B. TSRX | 3 | intended output changes (`simplification.md` steps 1-3) |
| C. legacy bugs | 15 | intended output changes that fix the bug (`simplification.md` steps 6-16) |
| D. walk order | 11 | numbering in source order (`simplification.md` step 26) and static values by scope (step 23), or port each one under the replay |
| E. not ported | 25 | port, or turn into a compile error with a code |
| F. `<Show>` | 9 | port, or stop lowering those `<Show>`s (keep the component) |
| G. invariants | 4 | stay as panics or internal errors in debug builds |

## Done

The flip is efe6aa02e on `rebuild-13-cutover` (from `rebuild-12-converge` dad04d05e with
`rebuild-lane2-plans` merged). The gates first ran on the merged head, and the long fuzz found
three differences there. They were fixed before the flip, along with the speed losses gate 12
found:

- 97d3d0cbd: SSR folds a child property's object value (`textContent={{ a }}`, a textarea's
  `value`) as legacy does (seed 0x10).
- b17e0ee71: an import or export as a label's or a branch's body is refused (`module declaration
  outside the module top`; seed 0x7).
- ccf7e10bf: a `<Show>` lowered in place contributes its ternary to the element or fragment
  holding it, in the JSX facts; `dynamics` moved to `solid_semantic::show` (seed 0x3).
- 76a014c36, e8bcf965e, 518495bb5: the semantic builder's counting walk, the JSX facts' hash map,
  the quadratic dev `loc` lookup, the per-node marker search and the full taken-names set.
- 5ba9e4053: TSRX without a source map is refused before the frontend runs. Legacy reports the
  frontend's errors, so they now count as fallbacks, not rebuilt compiles.
- 59483deed: the gate commands corrected (gates 4, 9 and 13).

Gates on 518495bb5, the flip's parent:

| # | Result |
| --- | --- |
| 1 | 5,615 inputs × 84 tasks, 358,856 comparisons, 0 differences |
| 2 | 280,006 questions, 0 disagreed, 0 unanswered; rewritten nodes 8,049 by the plan, 0 disagreed; static values and hoisted props 0 disagreed, 0 unanswered |
| 3 | 18,874 errors equal, 0 different |
| 4 | 0 outcomes moved for shared inputs; the 14,706 moved are all in the three lane-3 tasks or new probes |
| 5 | jsx/dom 4,721 / 4,832, jsx/ssr 4,705, jsx/universal 4,727, jsx/dynamic 4,722; no class G reason |
| 6 | passes, `KNOWN` empty |
| 7 | 11 seeds × 100,000, 0 findings |
| 8 | `test:rust` 168 / 135 / 180, clippy clean |
| 9 | native 7,459, native `both` 7,467; WASI 7,457 unset, `both` and `legacy` |
| 10 | 0 moved unset, `new`, `both` (8 sources, 39,072 outputs); vitest `SOLID_CORPUS_BOTH` 16/16 |
| 11 | dom 1/3,542, dom-hydratable 1/10,626, ssr 2/3,542, ssr-hydratable 4/7,084, universal 1/3,542, dynamic 1/3,542 (≤ 0.056 %) |
| 12 | best of 15, rebuild vs legacy: jsx/dom 234.84 vs 238.17 ms, jsx/ssr 255.43 vs 296.66, jsx/universal 210.56 vs 205.44 (+2.5 %), jsx/dynamic 228.57 vs 281.93, jsx/dom-hydratable-dev 320.48 vs 445.36; `cargo bench`: every benchmark within 2 % or faster (fixtures/universal +1.7 %) |
| 13 | identical under `legacy` and `both`, 0 mismatches: solid 942, element 11, web client 2,043, server 2,263, hydrate 818, `LOWER_SHOW` 1,995 |
| 14 | 14 examples, 16 builds ok; dom-hydratable 114/0, ssr-hydratable 114/0, dom 20/0 |
| 15 | passes with the stats assertion spawning `legacy` |

After the flip, with the variable unset: solid-diff 0 differences, native vitest 7,459 (routing
included), WASI vitest 7,457, the corpus ledger 0 moved with the stats above, the runtime suites
with the same counts as gate 13, and the examples at 114/0, 114/0, 20/0. The long fuzz, Rust
tests and benchmarks were not rerun after the flip, because their inputs do not change with
the default.

Open: the CI WASI toolchain pin (§1); `jsx/universal` is still 2.5 % slower than legacy; SSR dev
labels still scan the source for each `loc` (as legacy does, and still faster than legacy).
