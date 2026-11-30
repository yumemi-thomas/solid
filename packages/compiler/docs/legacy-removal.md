# Removing `solid_legacy`

This document lists every place that still depends on `crates/solid_legacy`, what replaces each
one, the order in which they come out, and how the harness works once there is no oracle. It
starts where `cutover.md` ends: `transform` defaults to the rebuild, and legacy is the fallback
for refusals and the rollback.

**Line numbers.** The same convention as `cutover.md`. Files in `solid_plan`, `solid_emit_dom` and
`solid_emit_ssr` are cited at lane 3 (cf9ffd42c), `src/legacy.rs`, `src/options.rs` and
`crates/solid_diff/tests/legacy_transform.rs` at lane 2 host (1a590ec5e), and everything else at
c54037103. Legacy is 34,478 lines of Rust (`crates/solid_legacy/src`, tests included).

## Progress

Branch `rebuild-14-legacy-removal`, from `rebuild-13-cutover` (afcfaa98d) with
`rebuild-lane3-refusals` (5608cb507) merged in.

| Step | State |
| --- | --- |
| 1. Portable snapshot | done. Keys are paths relative to the repository root (`Input::key`), the harness pins its working directory to `/` (not `packages/compiler`, as §3 first said: a relative `filename` resolves against it too, in the source-name and server-function tasks, so any checkout directory leaks into those hashes; file arguments resolve against the directory the harness started in), and `--record` / `--against` without a file use two default snapshots: `crates/solid_diff/snapshot.tsv` (committed: the in-repo inputs, 95,632 outcomes over 1,423 inputs, 11 MB, 2.1 MB gzipped) and `corpus/.cache/snapshot.tsv` (the fetched corpus, 263,735 outcomes, 43 MB; ignored, never committed: CI records it on `main` as an artifact). `S0` was recorded with `Legacy`. Gate: a second checkout of the same commit, with its own target directory, records a byte-identical `snapshot.tsv` and shows 0 moved against this one. A filtered `--against` (`--filter`, `--task`, `--inputs-from`) compares only the lines it recorded; a filtered `--record` needs an explicit file. |
| 2. Change the oracle | done. `solid-diff` with no mode flag runs the rebuild against both default snapshots. Without a corpus snapshot (a fresh checkout, and CI until it records one as an artifact), it compares the corpus inputs with legacy in-process instead, so the current CI step (`cargo run -p solid_diff --release`) keeps covering the corpus with no workflow edit. `--legacy` is the old in-process comparison for every input; with `--record`, `--against` or `--dump` it makes legacy the compiler recorded, compared or printed. `--record` records the rebuild. The `both` suite is gone from `corpus.test.js`, `examples-both.mjs` defaults to `--pipeline new`, and the corpus README says the ledger is the contract under the default pipeline only. The host still accepts `SOLID_COMPILER_PIPELINE=both` (and `pipeline-routing.test.js` still tests it) until the routing goes in step 6. CI (`main-ci.yml:58-65`) needs a maintainer's edit to record the corpus snapshot on `main` and pass it to pull requests; `--facts` stays in CI until step 7. |
| 3. Clear the refusals | done on the solid-diff inputs, one reachable refusal left (below). Batch 4 cleared every refusal a real input reached; batch 6 (`simplification-batch-6.md`, snapshot S6) made every unreached reason a compiled output or the internal compile error `solid/internal`; batch 5 (`batch-5-numbering-design.md`, S5) laid roots out in source order and removed the order.rs refusals. `rebuild-21-zero-refusals` removed the rest (S6.1 to S6.3): the four plan guards (C5a-d: JSX in a declaration pattern, a class property key or decorator, a class property arrow's parameters, a class inside a root) and `fragment inside a condition branch`, and made the splicers' and template registry's checks internal errors. The gate is met: `solid-diff --coverage --why` lists no fallback on any of the 55 tasks (every input of every task is compiled by the rebuild). One `Unsupported::new` remains, and it is reachable: `JSX in a copied expression` (`solid_plan/src/build.rs`, the two sites in `option_value` and `selection_value`), an SSR `<option>` whose `value`, `selected` or sole child holds JSX (`<option value={<b />}>`), which the server reads twice. No in-repo or corpus input has one. Batch 5's design left supporting it (a second copy laid out as a root of its own) as a separate decision; the other choice is a compile error with a code. Until it is decided, a module with one still falls back. |
| 4. TSRX typecheck front half | done. The front half had already moved into `solid_tsrx_typecheck` (dad04d05e), and the napi export (`src/typecheck.rs`) calls it. The `tsrx-projection` task in `solid_diff` now calls `solid_tsrx_typecheck` too (same error text: legacy's `CompileError` displays the `FrontendError` message). Left on legacy: the Rust API re-export `solidjs_compiler::project_tsrx_for_typecheck` (`src/lib.rs`), whose error type is legacy's `CompileError`; it moves with the Rust API module in step 6. |
| 5. Fuzzer on property checks | done. `solid_fuzz::properties` checks, per task: no panic; the same outcome twice, the second on another thread; and for code the rebuild printed (not a pass that returns its input as it is, not a module it refuses, which is legacy's output until step 3): the code parses as the compiler parses its input, printing it again gives the same code up to whitespace and comments, and it reads no `_el$`/`_tmpl$` it does not declare. Per input, span independence under dom, ssr (`hoistProps` off), universal and dynamic for modules without comments. `solid-fuzz` checks properties by default and compares with legacy under `--legacy`; the short gate (`tests/short.rs`, seed 0x5eed, 2,000 iterations) runs both, and asserts the property run checked at least 10,000 outputs and 1,000 span comparisons (17,267 and 1,632). Not done from §4.4: item 5 (no refusal) waits for step 3, and item 6's template check (`solid_html::validate` takes the attribute-free markup the plan validates, not the minified template, so the output's templates do not round-trip through it). Long seeds (`cutover.md` gate 7: 0x1, 0x2, 0x3, 0x4, 0x5eed, 0x7, 0xc, 0x10, 0x12, 0x13, 0xbeef; 100,000 iterations, `--all-tasks`): 0 findings, each checking about 2.57 million outputs and 84,000 span comparisons. |
| 6. Legacy out of the host | unblocked once `JSX in a copied expression` is decided (step 3). Then `Transformed::Unsupported` has no producer, and what is left is deletion. **The fallback:** `transform`'s fallback branch and `chained` legacy path (`src/exports.rs:208-216`), `rebuilt::transform_or_reason` / `try_transform`'s refusal half (`src/rebuilt.rs:173-190, 348`), `Transformed::Unsupported` and `refused`'s non-internal arm (`crates/solid_compile/src/lib.rs:387-399`), `Unsupported::new` and its `internal` flag (every `solid_plan::Unsupported` is then internal: it can become the internal error type), the refusal half of `src/stats.rs`, and the harness parts that assume a fallback: `Coverage::Fallback` and `--coverage --why` (`crates/solid_diff/src/lib.rs`, `main.rs`), `rebuilt_transform_falls_back_per_module` (`tests/control.rs:723`, it already asserts only compiled outputs), `crates/solid_compile/tests/refusals.rs`'s `not ported` case, and `errors.rs`'s `Source::Fallback` for transforms. **The rest of the host**, each its own decision as before: the `legacy`/`both` routing (`src/exports.rs:22-110` and the four passes' legacy closures), `src/legacy.rs` (215 lines), the Rust API re-exports in `src/lib.rs` (no rebuilt `compile`/`compile_program` yet: §2.1's `src/api.rs`), `project_tsrx_for_typecheck`'s legacy error type, the JS side (§2.6) and the docs. |
| 7. Delete `crates/solid_legacy` | blocked on step 6. Unchanged from §3: what still reads legacy after step 6 is the harness (`Legacy`, `--legacy`, `--facts`, `intended_change` in `tests/control.rs`, the fuzzer's `--legacy` check and `KNOWN_LEGACY`), both `trace` features, the `source_map: false` span clearer and the inventories. The fuzz gate's property half (`KNOWN`, empty) is the one that stays. |

**Simplification batch 1 landed** on `rebuild-15-simplify-landed`, with
`docs/simplification-batch-1.md` (steps 1, 2, 5, 6, 16 and 18) merged in. Against `S0` it moves
what that document lists, step by step, plus step 18's rename on two probes that lane 3 now
compiles and the base refused (`universal-conditions-deep.tsx`,
`universal-conditions-deep-cases.tsx`: 12 fields). The batch's probe header edits move legacy too
(966 outcomes on 18 probes; 3 probes are new). The snapshots are re-recorded as `S1`, and the
ledger's one moved file (solid-primitives `packages/date/dev/lib.tsx`) is updated. The batch's
harness checks against legacy stay until step 7: `intended_change` in `tests/control.rs`,
`unintended` in the fuzzer's legacy check, and the legacy gate's own known list (`KNOWN_LEGACY`;
the probes both branches added re-index the mutations, so it holds 67, 706, 907, 995 for step 16
and 903 for step 6). The property gate's list stays empty.

**Simplification batch 2 landed** on `rebuild-16-simplify2-landed`, with
`docs/simplification-batch-2.md` (steps 3, 4, 7, 8, 9 and 10) merged in. Against `S1` it moves
what that document lists, step by step, plus three inputs this line compiles and the batch's base
refused: step 4's fragment span on `universal-conditions-deep-cases.tsx` (2 maps) and solid-start
`SerovalViewer.tsx` (`jsx/dom/source-map`), and step 9's kept temps on lane 3's
`ssr-nested-ref-dropped.tsx` and `ssr-nested-temps-dropped-root.tsx` (10 fields each; lane 3 had
dropped the temps as legacy does, and refused the second). The snapshots are re-recorded as `S2`,
and the ledger's 266 `vite/client-dev` map halves are updated. As for batch 1, the batch's checks
against legacy stay until step 7: `intended_change` (with step 4's `fragment_array_spans` field
rule) in `tests/control.rs`, `unintended` in the fuzzer's legacy check, and `KNOWN_LEGACY`, re-indexed
again: 340, 1366, 1997 (step 8), 700, 1152, 1218, 1338, 1392 (step 9) and 706 (step 16). The property
gate's list stays empty.

**Simplification batch 3 landed** on `rebuild-18-simplify3-landed`, with
`docs/simplification-batch-3.md` (steps 1 to 4) merged in. Against `S2` it moves what that
document lists and nothing else: 170 outcomes on step 3's three probes (96 from the rule, 74
header comments), 365 new on its five probes, 0 in the corpus; step 4 moves nothing. The
snapshots are re-recorded as `S3`; the ledger does not move. `properties::known_defect` is gone
(its `(e as T) < b` entry, added on this line, is step 2's printer fix too), so the property run
checks every input that parses. `KNOWN_LEGACY` is batch 3's: 340, 1366 (step 8), 700, 1152,
1218, 1338, 1392 (step 9), 43, 329 (step 10), 706 (step 16), 1184, 1320, 1372, 1626, 1704 (batch
3 step 3); 1997 no longer comes up.

**Simplification batch 4 landed** on `rebuild-19-simplify4-landed`, with
`docs/simplification-batch-4.md` (every commit) and batch 5's step C0 (`solid-diff --canonical`,
harness only) merged in. Against `S3.1` it moves what that document lists and nothing else. The
merged tree records byte for byte what the batch's head records, so C0 moves nothing. Per
commit, the counts match the document's, except two. The objects commit's "158 + 73 new" is
85 + 73: the document counts the new outcomes twice. Step 19 moves 1,904 in-repo outcomes, not
1,824, all of them in `jsx/dynamic/dev` and `jsx/dynamic-hydratable-dev` (its corpus 5,475 is
exact). The snapshots are re-recorded as `S4`, and the ledger does not move (0 cells, as the
batch reported). Two follow-ups decided by the user land after it, each with its own snapshot:
a component ref that is an optional chain Babel drops is the compile error
`solid/ref-optional-target` (`S4.1`: the 5 new probes, `dom-components-refs.tsx`, and the two
Babel `components` fixtures, whose rejected lines the vitest suites leave out), and a ref target
holding JSX evaluates its object and key once and keeps its assignment (`S4.2`:
`dom-nested-ref-assignable.tsx` only). The landing's long fuzz run found that step 12 panicked
on a `<select>` with two `value` attributes in SSR. A bound select now leaves out every `value`
slot and reads the last (`S4.3`). After the fix, the same run (seed 0xb4, 100,000 iterations,
every task) has 0 findings. `KNOWN_LEGACY` is re-derived with the new probes (listed in batch 4's
doc), and `KNOWN` stays empty.

**Batches 5 and 6, and the last refusals, landed** on `rebuild-21-zero-refusals`, from
`rebuild-20-batch5` (batch 5, S5) with `rebuild-simplify-6` (batch 6) merged in. Against S5 the
merge moves batch 6's documented outcomes only (`dom-marker-claim-run.tsx`, 63, and the nine new
probes, 657), the same with `--canonical`; 0 corpus outcomes and 0 ledger cells (S6). Then, one
commit and one snapshot each: C5d, a class inside a root (S6.1); a fragment in a condition
branch's object is a value of its own, so the universal test is memoized as in DOM output and
Babel's (S6.2); C5a-c, with two splicing gaps those inputs reached: SSR walks a class property's
decorators, key and arrow-field parameters, and a root in a function's parameters captures `this`
where the parameters see it (S6.3; legacy and the rebuild wrote the capture at the top of the
body, which parameters do not see, for any function); and the splicers' and template registry's
checks become internal errors (no output moves). Each step moved only its probes and the probes
it stopped refusing; no corpus outcome moved. `KNOWN_LEGACY` was re-derived at each commit (each
new probe re-indexes the mutations); `KNOWN` stays empty. At the head: `solid-diff` 0 moved
against S6.3 (97,942 in-repo, 263,735 corpus outcomes); `--facts` 0 disagreed questions;
`--passes` no unexplained verdict (4,871 inputs); the fuzz gate passes, and seed 0xc0de
(100,000 iterations, every task, property checks) has 0 findings over 2,935,570 outputs and
84,916 span comparisons; `cargo test --workspace` 178, `--no-default-features` 140, with
`tsrx` 183, clippy clean; vitest (native release) 7,560 passed, ledger 0 cells; the
`packages/web` hydration suite 818 passed (7 expected failures).

**Step 5 findings.** The first long run (seed 0x1) found that SSR identified a bound
`<select value>` attribute by span, so with spans cleared every attribute was dropped: fixed
(5c9cc2c3b), output unchanged. The other findings are output defects legacy and the rebuild
share, each the subject of an intended output change, not of this plan. The fuzzer left their
inputs out of the output checks (`properties::known_defect`) until simplification batch 3
(`simplification-batch-3.md`, steps 1 and 2) fixed all three, and `known_defect` is gone:

| Class | Input | Output then | Output now |
| --- | --- | --- | --- |
| keyword member | `<class.v />` | `class.v`, not an expression | compile error (`solid/parse`) |
| dashed name | `<e-.m />`, `<t prop:s-={e} />` | `e-.m`; `_el$.s- = e` | compile error; `_el$["s-"] = e` |
| JSX operand | `(<a />) < b`, `(<a />)!` (TSX), `(a < b) > c`, `(e as T) < b` (TS) | printed without the parentheses | printed with them |

The `reprints` check compares without whitespace and comments: a static-marker comment before
a parenthesized expression (`/*@static*/ (a, b)`) is not kept by a second print, comments inside
a call's arguments reflow, and oxc prints `a < b > (c)` in TypeScript as it prints `a<b>(c)`.

## 1. Preconditions

1. The cutover has shipped. The default has been the rebuild for at least one minor release, and
   no rollback is open.
2. **No refusals remain.** Legacy can only go once the rebuild compiles everything legacy does.
   Concretely: `solid-diff --coverage` shows no fallback on any task,
   `rebuilt::transform_or_reason` (`src/rebuilt.rs:161-314`) never returns `Err` on solid-diff
   inputs or long fuzz runs, and `SOLID_COMPILER_STATS` reports 0 fallbacks on the corpus and the
   examples. `cutover.md` §6.8 says how each class of refusal gets there. Classes B and C, and the
   `dynamic option` refusal, end with intended output changes.
3. Intended output changes cannot be checked against legacy, so precondition 2 requires
   replacing the oracle first (steps 1-2). The order is therefore: snapshot, then
   simplifications that clear refusals, then ports of the rest, then removal.

## 2. Every remaining dependency

### 2.1 Host crate (`packages/compiler`)

| Dependency | Where | Replaced by |
| --- | --- | --- |
| Cargo dependency and features | `Cargo.toml:50-54`: `node = ["solid_legacy/node", …]` (dropped on lane 2 host, `:49`), `tsrx = ["solid_legacy/tsrx", "solid_compile/tsrx", …]`, `solid_legacy = { path = … }` | removed. `tsrx` becomes `["solid_compile/tsrx", "dep:solid_tsrx_typecheck"]` |
| Rust API re-exports | `src/lib.rs:6` `pub use solid_legacy::*`. Lane 2 host narrows it to the README API: `compile`, `compile_program`, `CompileOptions`, `CompileOutput`, `CompileError(Kind)`, `Generate`, `Renderer`, `SourceNames`, `Syntax`, `Wrapper`, `style`, and `project_tsrx_for_typecheck` without `node` (lane 2 `src/lib.rs:7-18`) | a host module (`src/api.rs`) with the same names over `solid_compile`. `compile` decodes `CompileOptions` the way `src/rebuilt.rs:161-314` decodes the napi options, then calls `solid_compile::transform`. `compile_program` calls `solid_compile::transform_module`, which needs a public `solid_syntax::Module` constructor (its `source` and `tsrx` fields are private, `crates/solid_syntax/src/lib.rs:18-24`). `style` comes from `solid_style`, and the projection from `solid_tsrx_typecheck` (§2.4). Keeping the names keeps embedders compiling. The README already calls the Rust API unstable (`README.md:239`), so the changeset can say so. |
| Legacy adapter | lane 2 host `src/legacy.rs` (215 lines: plain-option conversion, `UNSUPPORTED_GENERATE` preflight) | deleted. The unknown-`generate` error moves into `src/rebuilt.rs` with legacy's order: parse errors first, then the `requireImportSource` skip, then the message (`crates/solid_legacy/src/node_adapter.rs:16, 63-71, 167-194`) |
| Routing | `src/exports.rs`: `Pipeline`, `chosen_pipeline`, `pipeline`, `route`, `route_with`, `checked`, `same_result` (`:22-110`), the legacy closures of the four passes (`:123, 171, 195, 226-231`) and `transform`'s fallback and `both` check (`:247-268`) | each export calls `rebuilt::*` directly. `SOLID_COMPILER_PIPELINE` is no longer read, and the changeset says so. |
| Rebuild adapter | `src/rebuilt.rs:4-8` imports the napi types from `solid_legacy` (from `crate::options` on lane 2 host); `try_transform` and `transform_or_reason` return a refusal (`:152-164, 309-313`); `generate mode` and `dynamic option` (`:182, 229-231`) | `transform` returns `Result<TransformResult>`. `Transformed::Unsupported` (`crates/solid_compile/src/lib.rs:343-348`) and `solid_plan::Unsupported` become a compile error or go |
| Stats | `src/stats.rs` (215 lines; `:17` imports `solid_legacy::TransformOptions`) | deleted with the fallback it counts. `__tests__/pipeline-routing.test.js:86-129` goes with it |
| Typecheck export | `src/typecheck.rs:50` calls `solid_legacy::project_tsrx_for_typecheck` | `solid_tsrx_typecheck::project_tsrx_for_typecheck` (§2.4) |
| Host Rust tests | `tests/compile_program.rs`, `tests/host_independent_interface.rs`, `tests/removed_namespaces.rs`, `tests/tsrx_frontend.rs`, `tests/style_engine.rs`, `tests/tsrx_typecheck_projection.rs`, all through the re-exported `compile`/`compile_program` | unchanged if the API keeps its names. Otherwise they are rewritten against `solid_compile` |
| Benchmarks | `benches/compile.rs:18-22` calls the host exports | no change. They measure the rebuild from the cutover on |

### 2.2 Harness (`crates/solid_diff`)

| Dependency | Where | Replaced by |
| --- | --- | --- |
| Cargo dependency with `trace` | `crates/solid_diff/Cargo.toml:10` | removed |
| The legacy exports | `src/tasks.rs:6-9, 25-31` (`LEGACY`); on lane 2 host through `solidjs_compiler::legacy` (lane 2 `tasks.rs:6-31`) | removed. `REBUILT` loses its fallback (`src/tasks.rs:37-40`) |
| Option types | `src/tasks.rs:436-441, 494`, `src/lib.rs:13`, `src/facts.rs:14, 660` | the host's `options.rs` types (lane 2 host already does this) |
| Typecheck task | `src/tasks.rs:649-655` | `solid_tsrx_typecheck` |
| `Legacy` compiler | `src/lib.rs:43-53`; `src/main.rs` `--try` (`:83`), `--dump` (`:131`), `--bench` (`:326`), `--record` (`:391`), `--against` (`:399`), the comparison (`:431`); `src/errors.rs:11, 147` | §4 |
| Fact comparison | `src/facts.rs` (whole file; `:248-251` runs legacy under `capture_props_sites`, `capture_static_values`, `capture_classification`); `src/main.rs:147-252` (`--facts`) | deleted. What it checked becomes the rebuild's own tests (§4.3) |
| Control tests | `tests/control.rs`: `rebuilt_directives_honor_a_custom_directive` compares with legacy (`:287-307`); `rebuilt_transform_falls_back_per_module` (`:388`), the two precheck controls (`:541, 602`) and `rebuilt_errors_match_legacy` (`:1011`) assume a fallback | the directives case becomes a snapshot. The fallback and precheck controls go with refusals. Error parity is part of the snapshot, because `error` is one of the hashed fields (`src/snapshot.rs:22-37`) |
| Node-adapter tests | lane 2 host `tests/legacy_transform.rs` (121 lines: option defaults and error order on legacy) | ported to `rebuilt::transform`. They pin public defaults, so they stay |

### 2.3 Fuzzer (`crates/solid_fuzz`)

| Dependency | Where | Replaced by |
| --- | --- | --- |
| Differential check | `src/check.rs:8-11, 113` (`compare(&Legacy, &Rebuilt, …)`), `:186` | property checks (§4.4) |
| Gate | `tests/short.rs` (seed 0x5eed, 2,000 iterations, `KNOWN`) | the same seed and size, on the property checks |

### 2.4 TSRX

| Dependency | Where | Replaced by |
| --- | --- | --- |
| Typecheck projection, front half | `crates/solid_legacy/src/tsrx/project.rs` (1,151 lines), `tooling.rs` (58), `run_tooling_frontend`, `project_semantic` and `project_error` (`tsrx/mod.rs:28-40, 52-65`) | moved, unchanged, into `solid_tsrx_typecheck`. They use only `solid_tsrx` (`semantic`, `tape`, `style_projection`) and `solid_tsrx_typecheck::ProjectionMap` (`project.rs:18-30`), so the move is mechanical. `solid_tsrx_typecheck` gains a `solid_tsrx` dependency; `solid_tsrx` sits in a row above it (`DESIGN.md` crate table) |
| Lowering legacy shares | `solid_tsrx::lower::frontend`, called by legacy's `run_compiler_frontend` (`tsrx/mod.rs:42-50`); "moved from legacy, which imports it" (`crates/solid_tsrx/src/leaf.rs:4`, `lower.rs:3`) | stays. Only the comments change |
| No-map span clearing | `solid_tsrx::spans::clear_generated_spans(program, source_map)` with `source_map: false` (`AllSpanClearer`). Only legacy calls it that way (`solid_legacy/src/compiler.rs:363-366`); the rebuild always passes `true` (`crates/solid_syntax/src/tsrx.rs:56`) | the `false` branch is deleted after `simplification.md` step 1 |
| Frontend check before fallback | removed at the cutover: it ran the TSRX engine a second time on every module refused without a source map, whose errors legacy reports anyway | done |
| Style engine | `pub use solid_style as style` (`crates/solid_legacy/src/lib.rs:45`) | the host re-exports `solid_style` directly |

### 2.5 Trace hooks

| Hook | Where | Replaced by |
| --- | --- | --- |
| Legacy `trace` feature | `crates/solid_legacy/Cargo.toml:23-24`; `src/lib.rs:55-130` (`capture_static_values`, `capture_props_sites`, `capture_classification`, `StaticLookup`, `StaticAnswer`); `src/shared/bindings.rs:842`, `src/shared/attr_plan.rs:132, 144`, `src/shared/utils.rs:74, 100, 126, 161`, `src/ssr/props.rs:196, 206` | deleted with legacy |
| Rebuild `trace` feature | `crates/solid_emit_ssr/Cargo.toml:11`; `src/hoist.rs:314, 1269`; enabled by `crates/solid_diff/Cargo.toml:19` | deleted, or kept for `solid-dev --dump` (`DESIGN.md` Hosts) if that tool is built. Nothing compares it any more |

### 2.6 JS side

| Dependency | Where | Replaced by |
| --- | --- | --- |
| Routing test | `__tests__/pipeline-routing.test.js` (whole file: pipelines and stats) | deleted. The modes it compiles are already covered by the fixture suites |
| Corpus under `both` | `__tests__/corpus.test.js:8-12, 50-75` (`SOLID_CORPUS_BOTH`) | deleted. The ledger suite above it stays |
| Examples under `both` | `scripts/examples-both.mjs` (`SOLID_COMPILER_PIPELINE`, `SOLID_COMPILER_STATS`) | renamed `scripts/examples.mjs`: build every example and report failures |
| Docs | `corpus/README.md:30-33`; `README.md:182-239` (Rust API); `DESIGN.md:22-32` (contract item 1, "the old code stays in the tree as the oracle"), `:879-893` (Hosts routing), `:917-958` (Migration) | rewritten |
| Inventories | `docs/archive/legacy-dom-inventory.md`, `archive/legacy-ssr-inventory.md`, `archive/legacy-universal-inventory.md`, `archive/legacy-tsrx-inventory.md`: they cite legacy paths | moved to `docs/archive/` with a one-line banner. They still explain why the rebuild does what it does |
| `index.js`, `types.d.ts` | nothing legacy-specific | no change |

### 2.7 CI (a maintainer's edit; this plan does not touch `.github`)

| Step | Where | Replaced by |
| --- | --- | --- |
| Differential harness | `.github/workflows/main-ci.yml:58-65`: `cargo test -p solid_diff`, `cargo run -p solid_diff --release`, `-- --facts` | `cargo test -p solid_diff --release` and `cargo run -p solid_diff --release -- --against <snapshot>` (§4.1) |
| Corpus gate | `main-ci.yml:53-56` | unchanged: the ledger is already snapshot-based |

## 3. Order of removal

Each step is one commit, or one short series, with its own gate.

| Step | What | Gate |
| --- | --- | --- |
| 1 | **Make the snapshot portable.** Key outcomes by path relative to the repository (`src/snapshot.rs:53` keys by `input.path.display()`, an absolute path), and run `source-names/cwd-root` (`src/tasks.rs:481-482`) with the working directory set to `packages/compiler`. Then record `S0` with `Legacy`. | `--record` in two worktrees gives the same file; `Rebuilt --against S0` shows 0 moved (gate 1 of the cutover already says the two are equal) |
| 2 | **Change the oracle.** `solid-diff` compares the rebuild against the snapshot by default (§4.1). A `--legacy` flag keeps the in-process comparison while refusals remain. Retire `SOLID_COMPILER_PIPELINE=both`: the first intended change makes it fail on every affected module. Remove the `both` suite from `corpus.test.js` and the `--pipeline both` default from `examples-both.mjs`. From here on, the corpus ledger is updated under the default pipeline only. Under `legacy` it will move, and that is expected: `legacy` is a rollback, not a contract. | CI runs `--against`, which passes |
| 3 | **Clear the refusals.** Run the `simplification.md` steps that remove a refusal (steps 1-3, 6-16, 19 and 23), port the class E and F constructs, and turn class D into source-order numbering (step 26) or port each one. Each change updates the snapshot and the ledger in its own commit. | `--coverage`: 0 fallbacks on every task; corpus and examples under `SOLID_COMPILER_STATS`: 0 fallbacks |
| 4 | **Move the TSRX typecheck front half** into `solid_tsrx_typecheck` (§2.4) and point `src/typecheck.rs:50` at it | `tsrx-projection` task: 0 moved against the snapshot; `__tests__/tsrx-typecheck-projection.test.js` and `tests/tsrx_typecheck_projection.rs` pass |
| 5 | **Switch the fuzzer to property checks** (§4.4) | `cargo test -p solid_fuzz`; the long seeds from `cutover.md` gate 7 find nothing |
| 6 | **Take legacy out of the host.** Routing, `src/legacy.rs`, `src/stats.rs`, the refusal API in `src/rebuilt.rs`, the Rust API module (`src/api.rs`), the unknown-`generate` error, the JS side (§2.6) and the docs | vitest native and WASI, `pnpm run test:rust`, the runtime suites (`cutover.md` gate 13 without `both`), examples, ledger 0 moved |
| 7 | **Delete `crates/solid_legacy`.** Remove the Cargo entries, `Legacy` and `--facts` in `solid_diff`, both `trace` features, the `source_map: false` span clearer, and the `--legacy` flag from step 2. Archive the inventories. Run `cargo update -w` and check `Cargo.lock`. Every third-party crate legacy uses is also used by a rebuilt crate: `html5ever` and `markup5ever_rcdom` (`solid_html`), `htmlize` (`solid_plan`), the oxc crates, and `tsrx_*` (`solid_tsrx`). The lock file should lose only the legacy crate. | `cargo build --workspace`, `pnpm run test:rust`, `pnpm run lint`, vitest, snapshot 0 moved, CodSpeed no regression |

## 4. The harness without an oracle

### 4.1 Snapshots instead of a second compiler

- **Recording.** `solid-diff --record <file>` records the rebuild, not `Legacy`
  (`src/main.rs:391`). The format stays: one line per (task, input), with an FNV-1a hash for each
  of `code`, `map`, `css`, `css_hash`, `meta` and `error` (`src/snapshot.rs:11-37`), so a moved
  line names the field that moved.
- **Comparing.** `solid-diff --against <file>` runs the rebuild (`src/main.rs:397-428`). It exits 1
  if anything moved and lists the moves per task and field. This is the default CI check.
- **Where the snapshot lives.** The in-repo inputs are committed as
  `crates/solid_diff/snapshot.tsv`: the Babel fixtures, the 318 probes, the pass fixtures, and
  `packages/web/test` and `examples` (`src/inputs.rs:49-61`). The fetched corpus is third-party
  code, and its 84 tasks are too large to commit, so CI records it on `main` as an artifact and
  compares pull requests against it. The corpus ledger (`corpus/ledger/*.json`, 13 tasks) stays
  the committed contract for real code.
- **An intended output change.** As today (`DESIGN.md:22-32` item 2), one kind of change per
  commit, applied with `--record` and `corpus.mjs run --update`. The diff of `snapshot.tsv` and
  of the ledger shows every outcome it moved. For review, hashes are not enough. Add
  `solid-diff --dump <task> <path>` on the rebuild (today it dumps legacy, `src/main.rs:131`), and
  per-probe output files, `crates/solid_diff/probes/__snapshots__/<probe>.snap` (every task's
  output for that probe, one file per probe), so a pull request shows the actual text that
  changed for the probes. Fixture outputs are already reviewable through the expected files of
  the vitest suites.

### 4.2 Commands after removal

| Command | Meaning after removal |
| --- | --- |
| `solid-diff` (no flags) | `--against crates/solid_diff/snapshot.tsv` |
| `--record <file>` | records the rebuild |
| `--against <file>` | compares the rebuild with a snapshot |
| `--dump <task> <path>`, `--try <file>` | print the rebuild's output |
| `--coverage` | removed (no fallback is left), or kept as a count of inputs with templates or components per task |
| `--errors` | folded into the snapshot (the `error` field) |
| `--bench` | removed. CodSpeed (`benches/compile.rs`) is the performance gate |
| `--facts` | removed. §4.3 replaces it |

### 4.3 What `--facts` checked, as the rebuild's own tests

`--facts` proved that the fact layer answers what legacy asks. Without legacy, what remains worth
keeping is that the layers agree with each other:

- **Shapes and builders agree.** Gone with `simplification.md` step 26 (batch 5): there are no
  shapes. What replaced it is checked in release builds too: a root in the output with no layout,
  or a root laid out and never spliced, is the internal compile error `solid/internal`
  (`crates/solid_passes/src/jsx/dom.rs`, `ssr.rs`).
- **Spans do not matter.** `crates/solid_compile/tests/spans.rs` compiles with every span
  cleared, and the code must not change. It stays.
- **Static values and classification.** Golden tests in `solid_semantic` on the probes, recorded
  once from the last `--facts` run, until `simplification.md` step 23 changes the static-value
  rule on purpose.

### 4.4 The fuzzer without an oracle

Each generated or mutated input (`crates/solid_fuzz/src/generate.rs`) is checked for properties
that need no second compiler:

1. No panic in any task.
2. The output parses as a module with oxc, and the parse is lossless: printing it again gives the
   same code.
3. Determinism. The same input gives the same output twice, and with 1 and N threads.
4. Span independence. The input compiled with every span cleared gives the same code (as
   `tests/spans.rs` does, on fuzzed inputs).
5. No refusal and no internal-invariant error (`cutover.md` §6.7).
6. For DOM output, every template string round-trips through `solid_html::validate`, and the
   output names every `_el$`/`_tmpl$` it reads (the class of bug behind
   `DOM marker never declared` and issue 07).

A differential run against the last legacy-backed npm release is possible through Node, but it
gets worse with every intended change, because each change is one more normalization to apply
before comparing. It is useful only right after removal and is not worth maintaining.
