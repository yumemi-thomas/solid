# Simplification, batch 2: six intended output changes

Branch `rebuild-simplify-2`, from `rebuild-simplify-1` (93fe77df8). It holds the next six open
steps of `simplification.md`, in that document's order, one commit each:

| Step | Commit | What | Outputs moved (solid-diff) | Corpus ledger |
| --- | --- | --- | --- | --- |
| 3 | 682aff229 | SSR hoisted-props sites are the props objects the output wrote, not span starts | 0 | 0 |
| 4 | 032de84e5 | a DOM fragment's array is spanned like the fragment | 858 `map` fields, 448 inputs (279 corpus files) | 266 cells (`vite/client-dev` map half) |
| 7 | 636ef1c34 | a bare `this` ref is applied when callable; captures go in source functions | 109 fields, 2 probes | 0 |
| 8 | e9eea3e47 | a DOM hole claims no node inside its run as its marker | 83 fields, 3 probes | 0 |
| 9 | 87c01e66e | a nested one-part SSR template keeps its ref temps | 20 fields, 2 inputs | 0 |
| 10 | f6a25cc32 | `hoistProps` never captures the `Array` and `undefined` the builder writes | 22 fields, 2 probes | 0 |

Each step deletes the refusal that guarded the quirk and the code that reproduced it, and adds
no compatibility layer. Three of the six fix code that legacy gets wrong at runtime: a
`TypeError` (step 7) and two `ReferenceError`s (steps 8 and 10). The batch removes 4 fallbacks
to legacy under `jsx/dom`, 6 under `jsx/ssr`, 4 under `jsx/ssr/hoist-props-off`, 1 under
`jsx/universal` and 3 under `jsx/dynamic` (`--coverage`). It also removes seven refusal reasons
from the code: `SSR hoisted props of an unregistered object at a shared span start`,
`this as a ref or handler`, `this captured in a generated function`, `this captured at the end
of a class method list`, `SSR nested ref dropped`, `SSR hoisted ref with a shadowed Array` and
`SSR hoisted props with a shadowed undefined`. `DOM marker never declared` stays in the code as
an invariant check that no input reaches any more (step 8).

Not in this batch: steps 11, 12, 15, 17, 19-21 and 23-25 (open), the steps that need a decision
first, and the large structural steps (end of this document).

## How it was measured

The same method as batch 1. The in-process comparison, legacy against the rebuild
(`solid-diff` with no flag), started from batch 1's known differences: 1,955 on the base, which
is exactly batch 1's sum (550 + 151 + 128 + 58 + 205 + 863). Legacy is fixed, so a step's own
effect is the set of (task, field, input) differences that are new after it. No step made an
earlier difference go away. The end state is 3,047 differences (5,620 inputs × 84 tasks,
359,195 comparisons). The two new inputs are the probes steps 7 and 9 add.

**Per step:** solid-diff (moved outcomes by task and field, read one by one where few, checked
mechanically where many), `--coverage`, `--facts`, the fuzz gate (`cargo test -p solid_fuzz`,
seed 0x5eed, 2,000 iterations), the crate tests and the `control` test. Runtime proofs were
done for each behavior change (Node 26, jsdom 25.0.1, the workspace's `solid-js` and
`@solidjs/web` builds). Each case was compiled through the native addon twice:
`SOLID_COMPILER_PIPELINE=legacy` is the before, the default pipeline the after. The corpus
ledger was run read-only once at the end (`node scripts/corpus.mjs run`, and a script over
`corpus/lib.js` that lists every moved cell, since the CLI stops at 40 per source). Nothing was
written to it.

**`--facts`** stays at 0 disagreed and 0 unanswered for the JSX facts and the static values. For
hoisted props, step 3 first left 6,744 objects unanswered: legacy considers every object
spanned at a component's start, and a component without props writes an empty `{}` that was
not registered. Registering that object as a site, which hoists nothing, brings it back to 0.
After step 10 the hoisted-props comparison shows **4 disagreed**. They are exactly the two
step-10 probes in `ssr` and `ssr-hydratable`. In `ssr-hoist-props-array.tsx` legacy captures
`["o", "Array"]` and the rebuild `["o"]`. In `ssr-hoist-props-shadowed-undefined.tsx` legacy
keeps the literal and the rebuild hoists it. Modules the rebuild refuses there: 12, down from 19.

**Coverage** (`solid-diff --coverage`, fallbacks by first reason):

| Task | Before | After | Reasons gone |
| --- | --- | --- | --- |
| `jsx/dom` | 33 | 29 | `DOM marker never declared` 3, `this as a ref or handler` 1 |
| `jsx/ssr` | 36 | 30 | `SSR nested ref dropped` 3, `SSR hoisted props with a shadowed undefined` 1, `SSR hoisted ref with a shadowed Array` 1, `this as a ref or handler` 1 |
| `jsx/ssr/hoist-props-off` | 34 | 30 | `SSR nested ref dropped` 3, `this as a ref or handler` 1 |
| `jsx/universal` | 27 | 26 | `this as a ref or handler` 1 |
| `jsx/dynamic` | 32 | 29 | `DOM marker never declared` 2, `this as a ref or handler` 1 |

**What the harness changes need.** Each step adjusts the checks only as far as it must:

- `crates/solid_diff/tests/control.rs`. `intended_change(task, input)` names the moved
  outcomes of steps 7-10, by probe name, plus one `packages/web/test` file for step 9. Step 4
  moves maps on hundreds of real inputs, so it gets a field-level rule instead. A new
  `fragment_array_spans(task)` covers `jsx/dom/source-map` and `vite/client-dev`, and
  `assert_agrees` (which now holds the three copies of the equality assertion) compares every
  field but the map there. The code must still be legacy's. The refusal assertions of the
  removed reasons now assert that the probes compile: `dom-this-ref.tsx` and
  `dom-this-ref-forms.tsx` with templates, the two step-10 probes with components.
- `crates/solid_fuzz/src/check.rs`, `unintended`. Step 4 shows on 133 iterations of the short
  run, so the oracle accepts a map difference in `jsx/dom/source-map` or `vite/client-dev` when
  that task's code agrees.
- `crates/solid_fuzz/tests/short.rs`, `KNOWN`. Adding a probe changes the mutation seeds, so
  the list was re-derived twice (steps 7 and 9). It is now 279, 340 and 1366 (step 8); 700,
  1152, 1218, 1338 and 1392 (step 9); and 659 and 706 (step 16). Each is shrunk into
  `findings/`. Batch 1's 603 and the interim 311, 361 and 1499 (steps 16, 6 and 5) no longer
  differ at this seed, and their files are deleted.
- `crates/solid_plan/tests/build.rs`. Its three `this as a ref or handler` assertions now check
  that those forms plan, with one capture each.
- New probes: `dom-this-ref-forms.tsx` (step 7: component ref, handler, bound handler, class
  method) and `ssr-nested-ref-one-part.tsx` (step 9: module level, in a function, in a condition
  branch). `ssr-hoist-props-array.tsx` gains `MemberRef`, a hoisted site with a local `Array`
  (step 10). The header comments of the probes that pinned legacy's behavior now describe the
  new behavior, with their line counts kept.

`crates/solid_diff/src`, `src/` (host) and `crates/solid_legacy` are not touched.
`crates/solid_diff/tests/control.rs` and `probes/` are, as in batch 1.

## Step 3: SSR hoisted-props sites are the props objects the output wrote

**What changed.** `hoist::Registry` drops its span-start map (`starts`), the set of starts two
different components share (`shared`), `Lookup` and `hoist_props`'s `None`. With them goes the
`SSR hoisted props of an unregistered object at a shared span start` refusal in
`solid_passes::jsx::ssr`. The candidates are now the registered props objects only, by arena
address. A component without props registers its empty `{}` too.

**Why.** Since `rebuild-12-converge` the sites have been keyed by the props objects the builder
wrote. That is what fixed the 13 TSRX inputs the doc lists, so they already compiled at the
batch's base. The start map stayed only as legacy's candidate set, and its refusal was for an
unregistered object with a getter at a start two components share. No input of the snapshot or
the fuzz gate reaches that case.

**Outputs moved.** 0. Coverage unchanged. `--facts` hoisted props: 0 disagreed, 0 unanswered,
once the empty props object is a site (see above). Corpus ledger: 0.

**Risk.** Very low. The hoisting walk does not change, only what it may treat as a candidate.

**Runtime proof.** No output change.

## Step 4: a DOM fragment's array is spanned like the fragment

**What changed.** `solid_plan::Fragment::array_span` (the first JSX child's span, whitespace text
included) and `FragmentLayout::array_span` are deleted. The DOM builder spans an array of several
fragment children with the fragment's span. Universal and SSR output already did.

**Why.** Legacy's DOM transform spans the array like its first child, and its universal and SSR
transforms like the fragment. The rebuild carried that difference in two fields.

**Outputs moved.** 858 `map` fields on 448 inputs: 447 in `jsx/dom/source-map` and 411 in
`vite/client-dev`. No `code` field moves, and no universal, dynamic or SSR task moves. Of the
inputs, 279 are corpus files, 90 `packages/web/test` files, 32 Babel fixtures, 32 probes and 15
examples.

**Corpus ledger: 266 cells**, every one of them the `/<map>` half of a `vite/client-dev` cell.
The code half never moves. By source: ark-solid 83, tanstack-solid 64, kobalte 36,
solid-primitives 31, corvu 17, solid-start 14, solid-router 11, solid-devtools 10. For example:

```
solid-start  vite/client-dev  apps/fixtures/css/src/components/test.tsx  ce30d0e515/791cab87ba -> ce30d0e515/0d8b7906de
corvu        vite/client-dev  packages/otp-field/src/Input.tsx            86762b5204/664735adb6 -> 86762b5204/f8a460635b
```

**Example diff.** `export const v = (\n  <>\n    <b>{a()}</b>\n    <i />\n  </>\n);`,
`generate: "dom"`, `sourceMap: true`. Where the output's `[` maps back to:

```diff
-'[' at 5:17 -> 2:4   (end of line 2: the whitespace text after `<>`)
+'[' at 5:17 -> 2:2   (`<>`)
```

**Risk.** Very low. Maps only: a debugger stepping onto the array lands on the fragment.

**Runtime proof.** No code change.

## Step 7: a bare `this` ref is applied when callable; captures go in source functions

**What changed.** Three refusals go.

- `this as a ref or handler` (`solid_plan` `build.rs` and `component.rs`). A bare `this` as an
  element ref plans as `RefKind::Other`, and as a component ref as `ComponentRef::Call`. Those are
  the guarded forms that already exist for refs that cannot be assigned: the ref is applied only
  when its value is a function or an array. Handlers needed nothing: without the refusal they
  are handler expressions, the same output as legacy.
- `this captured in a generated function` and `this captured at the end of a class method list`
  (`order.rs`). A generated function never takes a capture. A capture made inside one goes to
  the source function around it. A class method's capture that no statement took goes at the
  method's top (`CapturePlacement::FunctionTop`). The traverse's `this capture left unplaced`
  check stays as the internal guard.

**Why.** Legacy's pre-pass writes `_self$` for a bare `this` and then reads it as a binding,
so it writes the assignable-ref fallback: `… : _self$ = _el$` for an element and
`… : _self$ = r$` in a component's ref method. Both assign the capture's `const`. A first
version planned `this` as a `const` would be planned, an unguarded callable ref. The runtime
proof showed that this still throws (`r is not a function`) when `this` is not callable. The
guarded form fixes that, and it equals legacy's output without the bad branch.

The two `order.rs` reasons are reached by no input of the snapshot or of the fuzz gate, and by
none of 14 handwritten attempts (Show callbacks, nested functions, class methods, module level).
Their clean placement is implemented as the doc states it, and nothing shows it.

**Outputs moved.** 109 fields (97 `code`, 12 `map`) on 2 probes. `dom-this-ref.tsx` moves 47 of
them: 2 per DOM, universal and dynamic task, and its SSR output does not move. The new
`dom-this-ref-forms.tsx` moves 62, SSR included, where legacy's component ref method had the
same assignment. Corpus ledger: 0.

**Example diff** (`dom-this-ref.tsx`, `jsx/dom`):

```diff
 export function f() {
 	const _self$ = this;
 	var _el$ = _tmpl$();
 	var _ref$ = _self$;
-	typeof _ref$ === "function" || Array.isArray(_ref$) ? _$ref(() => {
+	(typeof _ref$ === "function" || Array.isArray(_ref$)) && _$ref(() => {
 		return _ref$;
-	}, _el$) : _self$ = _el$;
+	}, _el$);
 	return _el$;
 }
```

`dom-this-ref-forms.tsx`, `jsx/ssr`, `<A ref={this} />`:

```diff
-	return A({ ref(r$) {
-		var _ref$ = _self$;
-		typeof _ref$ === "function" || Array.isArray(_ref$) ? _$applyRef(_ref$, r$) : _self$ = r$;
-	} });
+	return (() => {
+		var _ref$ = _self$;
+		return A({ ref(r$) {
+			(typeof _ref$ === "function" || Array.isArray(_ref$)) && _$applyRef(_ref$, r$);
+		} });
+	})();
```

**Risk.** Low. Only modules with a bare `this` ref move, and each of them threw before unless
`this` was a function.

**Runtime proof.** jsdom, `render`, five forms:

| Form | Before | After |
| --- | --- | --- |
| `<div ref={this}>`, `this` a callback (`bind.call(cb)`) | renders, callback called | the same |
| `<div ref={this}>`, plain call (`this` undefined) | `TypeError: Assignment to constant variable.` | `<div id="plain"></div>` |
| `<A ref={this} />`, `this` a callback | renders, callback called with the element `A` applies | the same |
| `<A ref={this} />`, plain call | `TypeError: Assignment to constant variable.` | `<b>A</b>` |
| `class Field { m() { return <div ref={this} />; } }` | `TypeError: Assignment to constant variable.` | `<div id="method"></div>` |

## Step 8: a DOM hole claims no node inside its run as its marker

**What changed.** With two or more holes in an element (each with its own marker, solidjs/solid
#2830), a hole claims the next template node's walk as its marker. It now claims it only when
that node comes after its run of holes (`slot_marker`, `index + 1 >= following`). A node inside
the run is a hole. The hole then gets its own `<!>` placeholder. The checks that every claimed
marker is declared by its node stay, as invariants no input reaches any more.

**Why.** `claim_following_walk` counts a folded value (`{`${x}`}` with a `const x`) as a
template node. When it directly follows a hole, the run of holes swallows it and inserts it as
a hole, so the claimed walk is never declared. Legacy then writes
`_$insert(_el$, a, _el$3)` with no `var _el$3` (a ReferenceError), or a later nested root's
element takes that number.

**Outputs moved.** 83 fields (78 `code`, 5 `map`) on the 3 probes that pinned it
(`dom-marker-claim-component.tsx`, `dom-marker-claim-run.tsx`,
`dom-static-child-marker-reused.tsx`), 3 per non-hydratable DOM task and 2 per dynamic task.
Hydratable output does not move, since hydratable holes get marker pairs. Corpus ledger: 0.

**Example diff** (`dom-static-child-marker-reused.tsx`, `jsx/dom`):

```diff
-var _tmpl$ = /* @__PURE__ */ _$template(`<div><svg><!><!>`);
+var _tmpl$ = /* @__PURE__ */ _$template(`<div><svg><!><!><!>`);
@@
 	var _el$2 = _el$.firstChild;
-	var _el$4 = _el$2.firstChild;
-	var _el$5 = _el$4.nextSibling;
+	var _el$3 = _el$2.firstChild;
+	var _el$4 = _el$3.nextSibling;
+	var _el$5 = _el$4.nextSibling;
 	_$insert(_el$2, () => {
 		return props.a;
 	}, _el$3);
@@
 		var _el$6 = _tmpl$2();
-		var _el$3 = _el$6.firstChild;
+		var _el$7 = _el$6.firstChild;
```

**Risk.** Low. Only elements with a folded value right after a hole, among two or more holes,
move, and each of them threw before.

**Runtime proof.** The probe's component, `render(() => <V a="A" b="B" c="C" />)`: before
`ReferenceError: _el$3 is not defined`, after
`<div><svg>A<!---->1<!---->B<!----></svg><span a="A" b="B" c="C"><i title="C"></i></span></div>`.

## Step 9: a nested one-part SSR template keeps its ref temps

**What changed.** The `SSR nested ref dropped` refusal is deleted (`solid_emit_ssr/src/lib.rs`).
A nested template of one part with temps is lowered like any root in an expression: its temps
are assigned in a sequence before its value and declared bare in the scope around it,
`var _ref$; … (_ref$ = r, _tmpl$2)`. The value stays the template's name, as it is for a
one-part nested template without temps. The doc wrote `_$ssr(_tmpl$N)`. The name is what
legacy writes in that position, and it renders the same.

**Why.** Where escaping leaves a nested element as written, legacy writes a one-part template
as its name before it places its temps. The ref's `_ref$`, and the evaluation of the ref
expression, are lost.

**Outputs moved.** 20 fields (16 `code`, 4 `map`) on 2 inputs, 2 per non-hydratable SSR task.
Hydratable templates carry a hydration key, so they never have one part.
`packages/web/test/hydration/ref-snapshot-read-5232.spec.tsx` moves 10 and the new probe
`ssr-nested-ref-one-part.tsx` moves 10. The other two refused inputs (`universal-nested-inline.tsx`,
`packages/web/test/portal.spec.tsx`) now compile to legacy's output. Corpus ledger: 0.

**Example diff** (`ref-snapshot-read-5232.spec.tsx`, `jsx/ssr`):

```diff
-	var _ref$4 = () => setN(1), _v$2 = () => _tmpl$;
+	var _ref$4 = () => setN(1), _v$2 = () => {
+		var _ref$5;
+		return _ref$5 = (el) => props.calls.push([el, n()]), _tmpl$;
+	};
```

**Risk.** Low. The HTML does not change. A nested ref expression with a side effect now runs on
the server, as every non-nested native ref's already does (`var _ref$ = expr;`, step 22's quirk).
The two now agree, and step 22 decides whether either runs.

**Runtime proof.** `renderToString`, `<div>{<span ref={track("nested")} />}<b ref={track("top")} /></div>`:
the HTML is `<div><span></span><b></b></div>` before and after. The refs evaluated are
`["top"]` before and `["top","nested"]` after.

## Step 10: `hoistProps` never captures the `Array` and `undefined` the builder writes

**What changed.** The refusals `SSR hoisted ref with a shadowed Array` and `SSR hoisted props
with a shadowed undefined` are deleted (`solid_passes/src/jsx/ssr.rs`). Nothing else changes.
The identifiers the builder generates have no reference into the source's scoping, so the
rebuild's hoister never took them for captures. The shared descriptor reads the global.

**Why.** A hoisted component ref method reads `Array.isArray`, and a spread element's call or an
option writes `undefined`. Legacy's `hoistProps` scans those as references. A binding of that
name becomes a capture (`const Array = this[_m$2]`), or makes legacy keep the props literal. In
the fuzz-found form the literal's getter then reads a local `const undefined` in its temporal
dead zone.

**Outputs moved.** 22 fields (16 `code`, 6 `map`) on 2 probes, 2 per SSR task with
`hoistProps`. `ssr-hoist-props-shadowed-undefined.tsx` is hoisted now. `ssr-hoist-props-array.tsx`
gains `MemberRef`, whose local `Array` is no longer captured. Its first function keeps its
literal (`el` is reassigned) and does not move. Corpus ledger: 0.

**Example diff** (`ssr-hoist-props-array.tsx`, `jsx/ssr`):

```diff
-var _m$ = Symbol(), _m$2 = Symbol();
+var _m$ = Symbol();
@@
-function _P$(_p, _p2) {
+function _P$(_p) {
 	this[_m$] = _p;
-	this[_m$2] = _p2;
 	this.ref = (r$) => {
 		const o = this[_m$];
-		const Array = this[_m$2];
@@
-	return Comp(new _P$(o, Array));
+	return Comp(new _P$(o));
```

**Risk.** Low. **Review point:** the builder's inline output still reads a local binding of that
name. Examples are the props literal when `hoistProps` is off or the site keeps it, and a
lowered `<Show>`'s `_$ssrElement("li", …, undefined, false)`. Legacy does the same. So with
`hoistProps` on, `Array.isArray` in a hoisted ref method is the global, and in a kept literal it
is the local binding. Writing `void 0` and a helper instead of the globals would fix the
inline case everywhere. That is a separate change and is not in this batch.

**Runtime proof.** `renderToString`, `function T(props) { const undefined = id(<Wrap on={props.on}><li {...props.s} /></Wrap>); return undefined; }`:
before `ReferenceError: Cannot access 'undefined' before initialization`, after
`<ul><li class="a"></li></ul>`.

## Found on the way (not a step)

`<p>{a()}{`${x}`}{"B"}</p>` with `const x = 1` renders `BA1`, in legacy and in the rebuild
alike. The literal goes into the template (`<p>B`), and both holes are appended with a `null`
marker. Nothing in this batch touches it. It looks like a candidate for the quirk list, near
step 8.

## Skipped: the steps that need a decision first

| Step | Why it waits |
| --- | --- |
| 13. Module declarations outside the module top | the clean form is a new compile error with a diagnostic code (public surface) |
| 14. Optional member refs | a new diagnostic code (public surface) |
| 22. SSR `_ref$` temps nothing reads | refs stop being evaluated on the server, a behavior change that needs a decision and a changeset |
| Feature-cost proof, the `passes` option | a new `transform` option (public API, `types.d.ts`) |

## Batch 3: the large structural steps

| Step | Why it is its own batch |
| --- | --- |
| 26. Numbering in source order, deleting `shape.rs` | renumbers every module with nested roots; needs the normalizing diff and CodSpeed |
| 27. SSR props-builder dedup | no output change; the gate is CodSpeed against `main` |
| 28. TSRX scanned, projected and parsed twice | needs a change in the pinned `tsrx-org/oxc` engine |

The open steps that are not structural stay next in the doc's order: 11, 12, 15, 17, 19, 20, 21,
23, 24 and 25.

## Full suites

On the batch head f6a25cc32, with `CARGO_BUILD_JOBS=6`:

| Suite | Result |
| --- | --- |
| `cargo test --workspace` | 167 passed, 0 failed |
| `--exclude solid_diff --no-default-features` | 135 passed, 0 failed |
| `--exclude solid_diff --no-default-features --features tsrx` | 179 passed, 0 failed |
| `cargo clippy --workspace -- -D warnings` | clean |
| vitest, native release build | 7,451 passed, 10 skipped, 8 failed: `__tests__/corpus.test.js`, one per corpus source. They show the 266 step-4 map halves and batch 1's three step-16 cells of solid-primitives `packages/date/dev/lib.tsx`. The ledger is not updated. |
| `cargo test -p solid_fuzz` (seed 0x5eed) | passes, `KNOWN` = 279, 340, 1366 (step 8), 700, 1152, 1218, 1338, 1392 (step 9), 659, 706 (step 16) |
| `solid-diff --facts` | 0 disagreed and 0 unanswered for facts and static values; hoisted props 4 disagreed (step 10's two probes × 2 tasks), 0 unanswered |

The test counts equal batch 1's: the batch changes assertions inside existing tests and adds
no test function.
