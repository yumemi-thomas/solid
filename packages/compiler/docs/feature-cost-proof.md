# Feature-cost proof: `transform`'s `passes` option

Migration step 8 (`DESIGN.md`, "Migration"): implement one real feature on the rebuilt
architecture, record everything it touched, and compare that with what the same feature would
need in `crates/solid_legacy`. The feature is the first candidate in `docs/simplification.md`
("Feature-cost proof"): a `passes` option that lets `transform` run the Vite plugin's
lazy → refresh → transform chain as one call, with one parse and one print.

This is a prototype on the branch `rebuild-feature-passes`. `passes` is a public API addition
and needs the maintainer's approval before it lands. The Vite plugin, which lives in another
repository, is not changed here.

## What

```js
transform(code, {
  filename: "src/App.tsx",
  generate: "dom",
  hydratable: true,
  dev: true,
  sourceMap: true,
  passes: {
    lazy: true,
    refresh: { bundler: "vite", fixRender: true, importSource: "solid-js/refresh" },
  },
});
```

- `passes.lazy` (`boolean`): the `transformLazy` pass. Like `transformLazy`, it does nothing
  without a `filename`.
- `passes.refresh` (`boolean | { bundler, fixRender, granular, importSource }`): the
  `transformRefresh` pass with that export's options and defaults (`true` means its defaults).
  `filename` and `sourceMap` come from `transform`'s own options, and `jsx` is always `false`.
- The passes run in the order lazy, refresh, then JSX. The order is fixed, as in `DESIGN.md`
  ("Passes").
- The result is `transform`'s result: one code string and one map against the source.
- Without `passes`, nothing changes: on the main line (after simplification batches 1 and 2),
  snapshot S2 shows 0 of 95,971 outcomes moved in the repository inputs and 0 of 263,735 in
  the corpus.

The Vite plugin's transform hook would replace its three calls with one:

```js
// today
let r = transformLazy(code, { filename: id, sourceMap: true });
if (!ssr) r = transformRefresh(r.code, { filename: id, bundler: "vite", fixRender: true, jsx: false, importSource: "solid-js/refresh", sourceMap: true });
const out = transform(r.code, { ...jsxOptions, filename: id, sourceMap: true });
// return the three maps for Vite to compose

// with passes
const out = transform(code, {
  ...jsxOptions, filename: id, sourceMap: true,
  passes: { lazy: true, refresh: ssr ? false : { bundler: "vite", fixRender: true, importSource: "solid-js/refresh" } },
});
// return out.map: already against the source
```

## How

`solid_compile::transform_module` (`crates/solid_compile/src/lib.rs`) parses once and prints
once. In between it runs two stages:

1. **Refresh on (or the `requireImportSource` skip):** it analyzes the untouched tree for the
   lazy and refresh facts, runs `Lazy` and `Refresh` on it, then analyzes again (a new semantic
   build) the tree those passes left, for the JSX facts and the plans, and runs `Jsx`.
2. **Lazy only:** one analysis of the untouched tree computes `Needs::LAZY` together with the
   JSX needs. `Lazy` and then `Jsx` run on those facts.

The host (`src/rebuilt.rs`) decodes `passes` into `solid_compile::Passes`. The export
(`src/exports.rs`) sends a module the rebuild refuses to `chained`. `chained` calls the three
exports in sequence, the way the plugin does now, so legacy compiles exactly what it would have
compiled in the chain. Then it composes their maps with `solid_kernel::compose_maps`, so the
fallback also returns one map against the source. Under `SOLID_COMPILER_PIPELINE=legacy` every
module goes through `chained`. Under `both`, the code must match the chain's, but the maps need
not.

No pass changed. `Lazy`, `Refresh` and `Jsx` were already `Pass` implementations, and the JSX
pass needed no change to lower a tree that refresh had changed.

### The open question: does the JSX pass cope with a tree refresh changed?

**Structurally, yes. Its facts have to be recomputed, though.** To test this, a temporary
variant computed every fact (lazy, refresh, JSX, plans) in one analysis of the untouched tree,
then ran all three passes on that tree. The JSX pass lowered every one of the 4,839 inputs
without a refusal, a panic or a lost root. Facts key nodes by `NodeId`, and refresh keeps the
ids of the nodes it moves. The generated `$$component(...)` wrappers are `NodeId::DUMMY`, and
nothing looks them up.

But 65 of those modules came out different from the chain:

- **64 differed in template and temp numbering.** Refresh hoists component `function`
  declarations to the top of the module. The chain's JSX transform then meets their roots
  first, so `_tmpl$`, `_el$` and the other temps are numbered in a different order.
- **1 differed semantically** (`crates/solid_diff/probes/ssr-nested-ref-dropped.tsx`, pinned by
  `the_jsx_pass_sees_the_declarations_refresh_moved` in `crates/solid_diff/tests/passes.rs`).
  Refresh hoists `function F` above `declare const r`. The JSX binding facts are positional:
  they record what legacy has learned when it reaches a root (`solid_semantic::bindings`). In
  the chain, `r` is not learned yet at F's root, so `ref={r}` compiles to the runtime check
  `typeof _ref$ === "function" || Array.isArray(_ref$) ? … : r = el`. With facts from the
  untouched tree, `r` is a known constant, and the output is `_$ref(() => r, el)`.

So refresh moves what the positional JSX facts describe. The JSX stage analyzes the tree
refresh left. That is a second semantic build, but no second parse or print. Lazy only appends
call arguments, which no JSX fact reads, so it keeps the single analysis, and the experiment
showed no lazy-caused difference. A new pass that moves declarations would need the same stage
boundary.

## Correctness

`solid-diff --passes` (`crates/solid_diff/src/passes.rs`) runs every input the `vite/*` tasks
take: the fixtures, this repository's Solid 2 code and the fetched corpus, 4,844 inputs. It
compares the one call with the chain for both Vite configurations. The chain is the three
rebuilt exports as the host routes them, with their maps composed into one, as the bundler
composes them. Code, CSS and errors must be the same bytes, or the difference must fall in a
class whose explanation the check verifies. `crates/solid_diff/tests/passes.rs` runs the same
comparison on the committed inputs (`cargo test -p solid_diff`).
`__tests__/transform-passes.test.js` checks the napi surface against the three real exports.

| verdict | `vite/client-dev` | `vite/ssr` |
| --- | ---: | ---: |
| Same bytes, maps included | 1,844 | 4,830 |
| Same code; maps give every position the same source position | 156 | 5 |
| Same code; maps differ only in column, or by one line (below) | 201 | 9 |
| Only dev locations differ, each of the chain's traced through the passes' map to the one call's | 2,508 (19,399 locations) | 0 |
| Only dev locations differ, beyond what the trace can follow | 25 | 0 |
| Positions and refresh signatures differ; the one call's signatures are `transformRefresh`'s on the source | 7 | 0 |
| The same once comments are set aside (reprinted without comments, positions blanked) | 84 | 0 |
| The chain's intermediate print dropped a `/*@static*/` marker | 2 | 0 |
| The same error at its position in the source | 17 | 0 |
| **Unexplained** | **0** | **0** |

These are the numbers on the main line after the merge. The prototype branch ran 4,839 inputs;
the 5 inputs added on the main line since are all the same bytes in both configurations, and
every other row is unchanged. The timing and the one-analysis experiment below were measured
on the prototype branch.

Every class of difference comes from one fact: the chain prints after each pass and parses that
output again.

- **Positions.** Dev `location` strings, refresh `location` metadata and error positions are
  computed from the code each pass is handed. In the chain that is the code the previous pass
  printed, so the chain's positions point into intermediate code that nobody sees. For
  example, `components.jsx:8:23` in the chain is `components.jsx:250:19` in the source, because
  refresh hoisted the component. The one call's positions are positions in the source. This is
  a fix for Vite dev builds. Where the trace can follow, each of the chain's 19,399 positions,
  traced through the passes' composed map, gives the one call's. The 25 the trace cannot
  follow were spot-checked by hand. They are refresh `location`s that the chain computed on
  lazy's printed code, and segments that start on another node.
- **Signatures.** Refresh signs a component by hashing it as printed from the code it is
  handed. In the chain that is lazy's printed code (when lazy changed the module). The one
  call's signatures equal the ones `transformRefresh` gives the source (checked per module).
  Switching a dev server from the chain to the one call changes these hashes once, which costs
  one remount.
- **Comments.** The printer drops comments between JSX attributes
  (`<Dynamic as={Fragment} // === ElementProps === …>`) and some inside JSX expression
  containers. The chain loses them, along with the line breaks they force on later code. The
  one call keeps them, as `transform` alone does.
- **Static markers.** One of the dropped comments can be `/*@static*/`. The chain then compiles
  the marked expression as dynamic: in
  `crates/solid_diff/probes/universal-conditions-fragments.tsx` the chain wraps the condition in
  a `memo`, and in `ssr-spreads.tsx` it passes `sig` instead of `sig()`. The one call compiles
  it as marked, as `transform` alone does (`the_one_call_keeps_static_markers_the_chain_drops`).
  This is a behavior fix for Vite dev builds.
- **Maps.** Where the code is the same bytes, the maps are compared position by position. In
  the 210 maps that differ, 888 of 11,990 positions point to another column of the same source
  line, and 3 to the next line (the end of an element versus the end of its last attribute).
  Composing two maps can only land on the nearest position the intermediate code maps. The one
  call maps from the source's own spans, which is the composition a bundler would get with no
  approximation. The check allows other columns on the same line and the adjacent line,
  nothing farther.

## Speed

`solid-diff --passes --time`: the 4,839 inputs, release build, single-threaded, best of 5
rounds. The three variants are interleaved in each round. The machine was shared with other
agents (load 15 to 30), so here are three runs:

| | single | chained (3 calls) | change | chained + maps composed |
| --- | ---: | ---: | ---: | ---: |
| `vite/client-dev` (lazy, refresh, DOM hydratable dev) | 528.4 / 528.1 / 524.8 ms | 647.8 / 664.8 / 652.8 ms | −18.4% / −20.6% / −19.6% | 743.0 / 727.8 / 744.1 ms |
| `vite/ssr` (lazy, SSR hydratable) | 447.2 / 377.0 / 416.1 ms | 506.1 / 432.8 / 498.5 ms | −11.6% / −12.9% / −16.5% | 509.1 / 430.1 / 488.0 ms |

**Single 528 ms vs chained 665 ms on the client, single 377 ms vs chained 433 ms for SSR**
(the middle run). The saving is smaller than "three parses and prints become one" suggests:

- Lazy returns its input without printing when it finds no `lazy()` call, which is most
  modules.
- The JSX analysis and emit dominate.
- The client path still runs two semantic builds, against the chain's three.

The plugin saves more than the table shows. It also crosses napi three times with the whole
module, and composes three maps in JavaScript. The "maps composed" column approximates that
second cost in Rust.

The one call does no work the chain does not do. It runs one parse instead of up to three, no
more semantic builds than the chain, and one print.

## Cost

### What the feature touched

The feature itself, in non-blank, non-comment lines added (removed in brackets):

| File | Crate / layer | Lines | What |
| --- | --- | ---: | --- |
| `crates/solid_compile/src/lib.rs` | pipeline | 103 (12) | `Passes`, `RefreshPass` (shared with `transform_refresh`), the two stages in `transform_module`, `run_passes`, the TSRX refusal |
| `src/options.rs` | host | 15 | `TransformOptions.passes`, `TransformPassesOption`, `RefreshPassOption` |
| `src/rebuilt.rs` | host | 35 (11) | decode `passes` (bundler decoding shared with `transformRefresh`) |
| `src/exports.rs` | host | 66 (2) | routing, `chained` (the fallback for refused modules and for `legacy`) |
| `src/lib.rs` | host | 4 (3) | re-exports |
| `crates/solid_kernel/src/lib.rs` (+ `Cargo.toml`) | kernel | 38 | `compose_maps`, for `chained` |
| `index.js` | JS | 34 | validate `passes` |
| `types.d.ts` | JS types | 7 | `TransformOptions.passes`, `TransformPasses` |
| `README.md` | docs | 1 | the option |
| `crates/solid_compile/tests/spans.rs`, `crates/solid_fuzz/src/properties.rs` | callers | 2 | `passes: Default::default()` |

That is **10 files, about 300 lines**. **No** file in `solid_passes`, `solid_semantic`,
`solid_plan`, `solid_emit_dom`, `solid_emit_ssr` or `solid_legacy` changed: no pass, fact,
plan or emitter was touched.

Verification, which is new tooling:
`crates/solid_diff/src/passes.rs` (218), `src/main.rs` `--passes` (81),
`src/tasks.rs` (86, the one-call task and the composed chain), `tests/passes.rs` (60),
`__tests__/transform-passes.test.js` (89).

About a third of the feature's lines exist only because legacy is still in the tree:
`chained`, `compose_maps` and the `both` comparison. Legacy compiles the modules the rebuild
refuses, and legacy has no tree pipeline, so a refused module has to take the three-call path
and still return one map. When legacy goes, these go too, and the feature is the pipeline
stage plus option decoding: about 170 lines in 5 files.

### Against the prediction

`docs/simplification.md` predicted "6 files in 3 Rust crates plus the host and the JS types; 0
emitter files". Here is the actual against each predicted row:

| Prediction | Actual |
| --- | --- |
| `transform_module` builds `[Lazy?, Refresh?, Jsx]` and gives one `analyze` call | **Wrong.** Refresh changes what the positional JSX facts describe, so a second analysis runs after refresh. Lazy does share the JSX analysis. |
| `PassCx`'s shared `Names` and `Imports` merge across passes | **Not what the code does.** `PassCx` has no `Names` or `Imports` (`crates/solid_passes/src/lib.rs`); `DESIGN.md` "Passes" shows them, but each pass builds its own. It works because the JSX stage's `TAKEN_NAMES` come from the re-analysis, which sees refresh's `_REGISTRY`, `_$$component` and the rest. |
| The passes themselves: no change | **Right.** |
| Harness: tasks `vite/client-dev-one-call`, `vite/ssr-one-call` | A mode instead (`solid-diff --passes`). A snapshot task would record the one call's outcome but could not say why it differs from the chain. The mode classifies each difference and checks the explanation. |
| 0 emitter files | **Right.** |
| (not predicted) | The legacy-fallback composition (`chained`, `compose_maps`); TSRX refused with `passes`. |

### The same feature in legacy (estimate)

From the structure of `crates/solid_legacy`:

| Change | Files | Estimate |
| --- | --- | --- |
| Option and conversion | `compiler.rs` (`CompileOptions`, `compile_inner` at `:301-333`), `src/legacy.rs` (`compile_options`) | ~30 lines |
| Split lazy into a tree pass and a string wrapper | `lazy.rs:45-95` (`transform_lazy` parses, runs `collect_targets` and `Rewriter` on a `Program`, prints) | ~20 lines moved |
| Split refresh the same way | `refresh/mod.rs:61-108` (builds `RefreshConfig`, parses, runs `RefreshTransform::run(&mut program)`, prints) | ~20 lines moved |
| Run them before the mode transform | `compiler.rs`: parse with `parse_program` (`:493`), run both, hand the program to `compile_lowered` (`:337`), which already takes a program (the TSRX frontend and `compile_program` use it) | ~20 lines |
| Audit node identity by span | Legacy keys nodes by `span.start` in the mode transforms: built-in shadowing (`shared/bindings.rs:354, 533`), SSR props sites and comments (`ssr/props.rs:179, 192, 785, 832`), module capture IIFEs (`shared/transform.rs:745`), coverage anchors (`shared/component_children.rs:374, 406`), SSR sites (`ssr/transform.rs:1136`). Every node refresh generates is spanned `0..0`, so it shares a key with whatever starts the module. The rebuild already refuses one such collision for TSRX (`"TSRX built-in shadowed at offset 0"`, `shares_shadowed_start`). Each site needs a proof or a refusal. | 5 files to audit; unknown fixes |
| Refresh's own analysis | `refresh/transform.rs:372-737` keys targets, context calls, render statements and dependencies by `span.start`. Safe when refresh runs first on the untouched tree, but lazy's `SPAN` arguments land in the same coordinate system. | audit |

That is about **6 files changed plus 5 to 6 audited**, roughly 90 lines, with an open-ended
risk in the audit.

One prediction in `docs/simplification.md` is wrong in legacy's favor. It said every mode
transform's binding scan "would now see refresh's output. All three are affected." That is
true, but it helps legacy. Legacy's transforms walk the tree they are given, learning bindings
as they go (`shared/bindings.rs`) and scanning taken names from the program
(`shared/transform.rs:367, 666`). So they get the positional semantics and refresh's names
right with no extra work. The rebuild precomputes the same positional facts, and that is why
it needs the second analysis.

### What this says

- **The cost of a pass in the rebuild is the pipeline stage, not the passes.** No pass, fact,
  plan or emitter changed, and the JSX pass lowered a tree another pass had restructured
  without modification. That is the layering's claim, and it held.
- **"Facts on the untouched tree" is a per-stage rule, not a per-module one.** A pass that moves
  declarations invalidates positional facts. The pipeline needs a stage boundary after such a
  pass: re-analysis, not reparsing. `Pass` has no way to declare this (say,
  `fn moves_declarations(&self) -> bool`). Today `transform_module` knows it about `Refresh`
  by name. Worth adding when a second such pass appears.
- **Legacy is cheaper to wire and riskier to trust.** Its walk-as-you-go transforms see the
  changed tree for free, but node identity by span start makes every generated node a possible
  collision. In the rebuild, identity is `NodeId`, and generated nodes are `DUMMY` and looked
  up by no fact. The risk moved to the cost of one re-analysis, which the harness measures.
- **The verification cost more than the feature**: about 530 lines against about 300. The
  difference classes it found are worth having: wrong dev locations and dropped `@static`
  markers are bugs in today's Vite dev builds, and the one call fixes them.

## What the architecture made hard

1. **Positional facts and restructuring passes.** This is the one real design finding (above).
   The fix is cheap (a second `analyze`), but the design's "analyze once, on the untouched tree" rule
   (`DESIGN.md:94-95`) holds only for passes that leave declarations where they are.
2. **`PassCx` is not what `DESIGN.md` says.** There are no shared `Names` or `Imports`. Each
   pass prepends its own imports, which happens to reproduce the chain's import order (the JSX
   helpers first, then refresh's).
3. **Legacy coexistence.** A refused module cannot take half the pipeline, so the host keeps
   a three-call fallback and composes maps in Rust. The composer is approximate, as every
   composer is, which is also why the one call's maps are better.
4. **TSRX.** `transformLazy` and `transformRefresh` do not read TSRX, so `passes` with a
   `.tsrx` module is refused (`"passes on TSRX"`) and takes the chain. That keeps the chain's
   errors.

## Reproduce

```sh
cd packages/compiler
node scripts/corpus.mjs fetch                     # once
cargo run -p solid_diff --release -- --passes     # exits 1 on an unexplained difference
cargo run -p solid_diff --release -- --passes --time
cargo test -p solid_diff --test passes
pnpm run build:debug && npx vitest run __tests__/transform-passes.test.js
```
