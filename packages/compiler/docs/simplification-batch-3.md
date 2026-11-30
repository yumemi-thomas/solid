# Simplification, batch 3: three output fixes and one deduplication

Branch `rebuild-simplify-3`. Its base is `bff1ff19c`, the main line's merge of
`origin/rebuild-14-legacy-removal` into `origin/rebuild-simplify-1` (batch 1). It is a
fast-forward from `origin/rebuild-simplify-1`. The legacy-removal line is needed because only it
has the property fuzzer (`solid_fuzz::properties::known_defect`) that step 2 changes. Batch 2
(`origin/rebuild-simplify-2`, approved) is merged in after step 2. One commit per step:

| Step | Commit | What | Outputs moved (solid-diff) | Corpus ledger |
| --- | --- | --- | --- | --- |
| 1 | 518647bb7 | a `prop:` name that is not an identifier is a computed member | 0 existing, 73 new (1 probe) | 0 |
| 2 | 7f5b359c9 | member tags that are not values are a compile error; the printer keeps operand parentheses | 0 existing, 219 new (3 probes) | 0 |
| — | b5af26041 | merge of batch 2 (approved) | batch 2's own, plus 16 on two main-line probes (step 9) | batch 2's (step 4 maps) |
| 3 | 7ab7569c5 | a DOM child that folds to text through a binding ends a run of holes (source order) | 96 on 3 probes, 74 header-only, 69 new (1 probe) | 0 |
| 4 (27) | 7618e44a6 | one copy of the props-object leaf builders, in `solid_props` | 0 | 0 |

Steps 1 to 3 fix output defects that legacy shares and that `simplification.md` does not list.
Step 1 and step 2 come from the fuzzer's known defects, and step 3 is the DOM child-ordering
report. Step 4 is `simplification.md` step 27. The TSRX double parse (step 28) is blocked. The
source-order numbering (step 26) moves to a final batch. Both are covered at the end of this
document.

## How it was measured

**The comparison.** On this base, `solid-diff --record <file>` records the **rebuild**
(legacy-removal step 2). Each step was compared with the one before it: a snapshot was recorded
with the previous step's binary (in-repo inputs and the fetched corpus, about 360,000 outcomes),
then `--against` it with the new binary. A step's effect is exactly what moved. Every moved
outcome was read, either one by one or, where many, by script against Babel's output. Anything
outside the step's scope that moved was fixed or narrowed before the commit. New probes show as
new outcomes (`[*]`), and they are counted apart.

**Per step:** solid-diff, the fuzz gate (`cargo test -p solid_fuzz`, seed 0x5eed, 2,000
iterations: the property run and the legacy run), `crates/solid_diff/tests/control.rs`, the
touched crates' tests, and, where behaviour changes, a runtime proof. The proofs use the native
addon, Node 26, jsdom, and the workspace's `solid-js` and `@solidjs/web` builds (browser
conditions). Each case runs through `SOLID_COMPILER_PIPELINE=legacy` (before: legacy writes what
the base wrote for each of these cases) and through the default pipeline (after). The corpus
ledger was run read-only (`node scripts/corpus.mjs run`) at the end. Nothing was written to it.

**What the harness changes need.**

- `crates/solid_diff/tests/control.rs`: `intended_change` names each step's probes (steps 1, 2,
  3). The refresh agreement test skips them. The precheck test counts only
  `Rejected::Unsupported` as a refusal (step 2 adds `Rejected::Error`).
- `crates/solid_fuzz/src/properties.rs`: `known_defect` is deleted (step 2). The property run
  checks those inputs again, and its known list stays empty.
- `crates/solid_fuzz/tests/short.rs`, `KNOWN_LEGACY`: every new probe re-seeds the mutations,
  so the list is re-indexed at each step and at the merge. Each listed iteration is shrunk into
  `findings/`. Iterations that no longer come up are removed with their findings. At the
  head: 43, 329 (step 10); 340, 1366 (step 8); 700, 1152, 1218, 1338, 1392 (step 9); 706
  (step 16); 1184, 1320, 1372, 1626, 1704 (batch 3 step 3).
- New probes: `dom-prop-dashed-names.tsx`, `dom-error-keyword-member-tag.tsx`,
  `dom-error-dashed-member-tag.tsx`, `print-parenthesized-operands.tsx`,
  `dom-child-order-folded.tsx`. The headers of `dom-marker-claim-component.tsx` and
  `dom-static-child-marker-reused.tsx` (step 3), and of `ssr-nested-ref-dropped.tsx` and
  `ssr-nested-temps-dropped-root.tsx` (merge), now describe the new output. Their line counts
  are unchanged.

`crates/solid_diff/src`, `src/` (host), `crates/solid_legacy`, `.github` and the corpus ledger
are not touched.

## Step 1: a `prop:` name that is not an identifier is a computed member

**What changed.** The DOM builder's member write (`member_target`, `solid_emit_dom/src/build.rs`)
emits `_el$["max-length"]` when the name is not an identifier name, and `_el$.name` otherwise.
That covers the static write, the effect setter, and the hydratable and dev forms. Universal and
SSR output already name the property by string.

**Why.** `<my-el prop:max-length={x} />` compiled to `_el$.max-length = _v$`, which does not
parse. Legacy writes the same.

**Outputs moved.** 0 existing outcomes, 73 new (the probe, in every task). No corpus or fixture
input has a dashed `prop:` name.

**Example** (`jsx/dom`):

```diff
-	e !== _p$?.e && (_el$.max-length = e);
+	e !== _p$?.e && (_el$["max-length"] = e);
```

**Runtime proof.** `<my-el ref={el} prop:max-length={n()} prop:aria-x="s" />`, `setN(7); flush()`.
Before: `SyntaxError: Invalid left-hand side in assignment` at load. After:
`el["max-length"]` 3, then 7; `el["aria-x"]` `"s"`. Hydratable output gives the same.

**Risk.** Very low. Before this, the output did not parse.

## Step 2: member tags that are not values, and the printer's operand parentheses

These are the fuzzer's three known defect classes, all shared with legacy.

**What changed.**

- *Keyword member and dashed name.* `<class.v />` and `<e-.m />` were written as `class.v` and
  `e-.m`. Now the syntactic precheck that every JSX mode runs (`solid_plan::precheck`) raises
  `solid/parse`: "A JSX member tag must start with an identifier or `this`: `class` is a
  reserved word (l:c)", or "… `e-` is not an identifier". It uses an existing code, so no new
  diagnostic code is added. After a refusal, the walk goes on for this check alone, so a refused
  module never falls back to legacy with such a tag. `precheck` returns a new
  `Rejected { Unsupported, Error }`. A dashed property (`<a.b-c />`) is already oxc's parse
  error. `this` is a `ThisExpression`, so `<this.v />` is unaffected. Being syntactic, the error
  is reported before any transform error, the way a parse error is.
- *Operand parentheses.* oxc's printer (an external crate) decides parentheses by precedence
  alone. It wrote `<a /> < b`, `<a />!`, `a < b > c` and `e as T < b`, which do not read back:
  the first two do not parse, and the last two read as type arguments in TypeScript.
  `solid_kernel::print` now takes `&mut Program` and the allocator. First, it puts each such
  operand in a one-expression sequence, which the printer parenthesizes there: JSX in a
  comparison or under `!`, `a < b` on the left of `>`/`>=`, and `as`/`satisfies` on the left of
  `<`. Other chains (`e < f <= g > h`) read back as they are and print as before. A first cut
  wrapped every comparison inside a comparison and moved `refresh-signature-syntax.tsx`, so it
  was narrowed.
- `known_defect` is deleted, and the property gate stays green.

**Outputs moved.** 0 existing outcomes, 219 new (three probes × 73 tasks). JSX operands only
survive in the passes that keep JSX (`refresh/*`; `lazy` returns its input when nothing changes),
and the TypeScript forms show everywhere.

**Examples.** `refresh/vite`:

```diff
-export const one = <a /> < b;
-export const four = b < c > c;
-export const five = x as T < y;
+export const one = (<a />) < b;
+export const four = (b < c) > c;
+export const five = (x as T) < y;
```

`jsx/dom`, `<class.v label="x" />`: legacy wrote `_$createComponent(class.v, { label: "x" })`.
The rebuild reports `A JSX member tag must start with an identifier or `this`: `class` is a
reserved word (4:19)`.

**Runtime proof.** `transform("export const a = <class.v />")` before:
`_$createComponent(class.v, {})`, `SyntaxError: Unexpected token '.'` at load. After: the compile
error above. The refresh → transform chain on `(<a />) < b` before: the refresh output fails the
next transform ("Adjacent JSX elements must be wrapped in an enclosing tag"). After: it compiles.

**Perf.** The print walk is one extra `VisitMut` per printed module. `--bench`, `jsx/dom`,
rebuilt, best of 15, alternating: 248.4 / 256.3 ms before, 249.6 / 251.7 ms after (noise).

**Risk.** Low. One review point: the error code is `solid/parse` for a check made after
parsing. A dedicated code would be public surface (see steps 13 and 14).

## The merge of batch 2

Batch 2 is built on `rebuild-simplify-1` without the legacy-removal line. One conflict needed a
real decision. On the legacy-removal line, 3b98675aa had made the SSR builder *drop* a nested
one-part template's temps to match legacy, refusing only when the temps held a root ("SSR
nested temps dropped"). Batch 2's step 9 deletes the refusal and assumes the builder keeps the
temps. Merged as written, the drop would have been silent: a select value's `<b />` was never
lowered, and `_$ssrSelect` was imported and unused. `build_template` keeps the temps again, as
batch 2 assumes. `ssr-nested-ref-dropped.tsx` and `ssr-nested-temps-dropped-root.tsx` move with
step 9 (8 outcomes each), and DESIGN.md says so:

```diff
-var _v$ = on ? _tmpl$2 : "q";
+var _v$ = on ? (_s$ = _$ssrSelect(() => fn(_$ssr(_tmpl$3))), _tmpl$2) : "q";
```

The other conflicts are mechanical. In `solid_passes` jsx/ssr.rs, batch 2's step 10 goes in
alongside the coverage-pragma anchoring. `control.rs` takes both sides. `short.rs` takes the
legacy-removal structure with both sides' entries, re-indexed. Against step 2, the merge moves
1,088 outcomes: batch 2's (steps 4, 7, 8, 9 and 10, as `simplification-batch-2.md` lists them)
and the 16 above.

## Step 3: a DOM child that folds to text through a binding ends a run of holes

**What changed.** `run_end` (`solid_emit_dom/src/lower.rs`) also ends a run of adjacent holes at
a value that folds to text through a binding. That value is then a text node of the template,
as a literal is, and as in Babel, and the holes before it take it as their marker. An empty
value folded through a binding stays in the run, as step 8 left it.

**Why.** `const unit = "items"; <p>{count()}{` ${unit}`}{"!"}</p>` compiled to template `<p>!`
with `_$insert(_el$, count, null); _$insert(_el$, ` ${unit}`, null);`, and it rendered
`<p>!3 items</p>`. The run ended only at a literal, so the folded template literal was inserted
as a hole. Meanwhile `slot_count` (a folded value is no slot) saw one hole and gave neither
insert a marker. Legacy writes the same. The Babel plugin writes `<p> items!` and
`_$insert(_el$, count, _el$2)` with `_el$2 = firstChild`, and the rebuild now writes exactly
that.

**Outputs moved.** 96 outcomes from the rule, on three existing probes (32 each), only in
`jsx/dom*`, `jsx/dynamic*` and `vite/client-dev`: `dom-holes-values.tsx`,
`dom-marker-claim-component.tsx` and `dom-static-child-marker-reused.tsx`. On the last two
probes, 74 more are their edited header comments only (checked: no code line differs outside
the DOM tasks). 69 new: `dom-child-order-folded.tsx`. Corpus: 0. Against Babel (the plugin in
this repo), the templates of the moved probes are now Babel's, in DOM and hydratable DOM output,
for the two step-8 probes and every moved line of `dom-holes-values.tsx`. One template of the
latter differed from Babel before and still does (`<p>2`, a line this step does not touch).

**Examples** (`jsx/dom`):

```diff
-var _tmpl$ = /* @__PURE__ */ _$template(`<video><!><!><!>;`);
+var _tmpl$ = /* @__PURE__ */ _$template(`<video>1<!>;`);
```

```diff
-var _el$16 = _tmpl$();
-_$insert(_el$16, sig, null);
-_$insert(_el$16, label, null);
+var _el$16 = _tmpl$2();
+var _el$17 = _el$16.firstChild;
+_$insert(_el$16, sig, _el$17);
```

**Hydration.** It also fixes a mismatch. For `<p>{sig()}{label}</p>`, the hydratable DOM template
was `<p><!$><!/><!$><!/>` while the SSR side folded `label` (`<p><!--$--><!--/-->const</p>`).
The DOM template is now `<p><!$><!/>const`.

**Runtime proof** (jsdom, then `setCount(4); flush()`):

| Input | Before | After |
| --- | --- | --- |
| `<p>{count()}{` ${unit}`}{"!"}</p>` | `<p>!3 items</p>`, then `<p>!4 items</p>` | `<p>3 items!</p>`, then `<p>4 items!</p>` |
| `<p>{count()}{n}<b /></p>` (`const n = 2`) | `<p><b></b>32</p>` | `<p>32<b></b></p>` |
| `<p>a{count()}{unit}{count()}b</p>` | `a3<!---->items<!---->3<!---->b` | `a3<!---->items3<!---->b` |

**Not fixed here: an empty folded value.** At the base and in legacy, an empty folded value
before a non-text sibling still misorders: `<video>{t}{""}<Other /><c /></video>` appends the
component after `<c>`, and `<p>{count()}{blank}{"!"}</p>` with `const blank = ""` renders `!3`.
Babel treats an empty value as absent. A first cut made an empty value a hole in every DOM
helper. That fixed the order, but it broke Babel parity on `{count()}{""}tail` (`<div><!>tail`
where Babel writes `<div>tail`, `parity-probes.test.js`), so it was taken out. Doing "absent"
properly needs a children filter across the DOM lowering, plus the universal and SSR sides for
hydration. **Review point:** that is a follow-up.

**Risk.** Low to medium. Only DOM templates and markers change. The hydratable DOM now agrees
with SSR where it did not before.

## Step 4 (simplification step 27): one copy of the props-object leaf builders

**What changed.** A new crate below both emitters, `solid_props`, holds the props-object leaf
builders each emitter had copied: `key`, `init_property`, `getter` (with setup statements; SSR's
callers pass none), `getter_with_statements`, `ref_method`, `callable_test`, `apply_ref`,
`function`, `statement`, `without_ts`, `is_identifier_key` and `RESERVED_WORDS`. Seven were
byte-identical, and four built the same AST through different local helpers. Each is
`#[inline]`, so the DOM keeps them inlined across the crate boundary without LTO, which was
DESIGN.md's reason for the copy (DESIGN.md updated). Three parts stay per emitter because they
differ in behaviour: the layout walks (`build_component` / `component`, children, fragments),
`build_callee` (SSR sets the tag's reference id and never renames `this`), and `memo_wrap`.

**Outputs moved.** 0 of 360,071.

**Perf** (`--bench`, best of 15, rebuilt, alternating): `jsx/dom` 256.4 / 255.7 ms before,
253.3 / 255.5 ms after. `jsx/ssr` 281.3 / 285.0 ms before, 289.8 / 273.8 ms after (noise). The
emitters lose 461 lines, and the crate has about 230.

**Risk.** Performance only, and measured flat. CodSpeed on the PR is the real gate.

## Not in this batch

| Step | Why |
| --- | --- |
| 28. TSRX scanned, projected and parsed twice | Blocked upstream. Every engine entry point (`tsrx_parser_engine::parse_tsrx*`, pinned at `tsrx-org/oxc` 218e90ed) scans, projects and parses internally, and `TsrxParseResult` exposes neither the overlay nor the projection. One scan and one parse needs an engine API that takes `leaf.rs`'s overlay and projection, or returns them. That is a change in `tsrx-org/oxc`. |
| 26. Source-order numbering, deleting `solid_emit_dom/src/shape.rs` | Moved to a final batch after batches 3 and 4 (coordinator). Assessed: `shape.rs` is not only a numbering mirror. It is the input of `solid_plan::traverse` (`order.rs`, 1,718 lines), which decides when each root is laid out and so where its setup goes. A parent's layout reads its nested roots' (`has_setup`), and SSR runs the same traversal through its own `shape.rs` (615 lines). So the step replaces the traversal for every mode at once. |
| 13, 14. New diagnostic codes | public surface: needs a decision |
| 22. SSR refs stop running on the server | behaviour change: needs a decision and a changeset |
| The `passes` option | another agent's work |

## Full suites

On the batch head 7618e44a6, with `CARGO_BUILD_JOBS=6`:

| Suite | Result |
| --- | --- |
| `cargo test --workspace` | 169 passed, 0 failed |
| `--exclude solid_diff --no-default-features` | 136 passed, 0 failed |
| `--exclude solid_diff --no-default-features --features tsrx` | 180 passed, 0 failed |
| `cargo clippy --workspace -- -D warnings` | clean |
| vitest, native release build | 7,451 passed, 2 skipped, 8 failed: the corpus ledger's 8 sources, below |
| `cargo test -p solid_fuzz` (seed 0x5eed) | both runs pass, with the known lists above |

**Expected ledger failures** (vitest `corpus.test.js`, all 8 sources, 270 moved cells). None
come from this batch: solid-diff shows its steps move no corpus outcome.

- Batch 2, step 4 (fragment array spans): `vite/client-dev` cells whose map half alone moves.
  All 199 cells the run lists are this kind. `ark-solid` and `tanstack-solid` print 40 of their
  83 and 64.
- Batch 1, step 16: solid-primitives `packages/date/dev/lib.tsx` (`jsx/ssr`,
  `jsx/ssr-hydratable`, `vite/ssr`, and the Babel verdict `~~~DD~~ -> ~~~~~~~`). The main line
  recorded it in 1833db8c5, which this branch does not have.

The ledger is not updated here. The main line re-records it, and the solid-diff snapshot, when
it lands the batches.
