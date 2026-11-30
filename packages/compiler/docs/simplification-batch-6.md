# Simplification, batch 6: empty folded values, and the unreached refusals

Branch `rebuild-simplify-6`, from `origin/rebuild-simplify-4` (d7c3c31d5, batch 4), with
`rebuild-19-simplify4-landed` (9a63ce783, batch 4 landed with its two follow-ups, snapshot S4.3)
merged in at e669c85de. The batch does two things. It finishes batch 3's follow-up: a value that
folds to the empty string is no child. And it clears every refusal reason batch 4 left
unreached: each one now compiles to the clean output, or is a compile error. Only batch 5's
reasons are left. Batch 5 (`docs/batch-5-numbering-design.md`) deletes `solid_plan::traverse`,
`order.rs` and both `shape.rs`, so this batch does not touch them. There is one commit per group:

| Commit | What | Refusals gone | Outputs moved (in-repo / corpus) | Ledger |
| --- | --- | --- | --- | --- |
| 732785b0c | step 1: a value that folds to `""` is no child, in every mode | | 38 on 1 probe, 25 header-only, 73 new (1 probe) / 0 | 0 |
| e669c85de | merge of `rebuild-19-simplify4-landed` (S4.3) | | 0 beyond step 1 | |
| 8ec6d458a | step 2a: broken invariants are one internal compile error; host configuration errors; a lone-surrogate string is not folded | 22 reasons (below) | 73 new (1 probe) / 0 | 0 |
| 3105ab5b2 | step 2b: values legacy folded, split or dropped are written as they are (simplification step 15 among them) | 7 reasons | 292 new (4 probes) / 0 | 0 |
| 6817012ce | step 2c: scoping decides built-in shadowing (step 11); a marked `<Show>`; universal fragment conditions | 5 reasons | 219 new (3 probes) / 0 | 0 |
| 62c75e310 | clippy on step 1 (`Option::replace`) | | 0 / 0 | 0 |

"Outputs moved" counts the (task, input) outcomes whose hash changed between the snapshots
before and after the commit. In step 2 every moved outcome is a new probe: no existing input,
in the repository or in the corpus, moves. Before step 2, every one of its inputs was refused,
so `transform` returned legacy's output for it.

## How it was measured

The base snapshot was recorded with `solid-diff --record` at d7c3c31d5 (in-repo and corpus
inputs in one scratch file, 360,144 outcomes). Step 1 was measured against it. For the merge, S4.3
was recorded from a scratch checkout of 9a63ce783 with its own target directory, deleted after.
Its in-repo part reproduced the committed `crates/solid_diff/snapshot.tsv` byte for byte.
Against S4.3, the merged branch moved exactly step 1's two probes (136 outcomes) and 0 corpus
outcomes. From then on, each commit's effect is the difference between the scratch snapshots
recorded before and after it. The committed snapshots are not re-recorded: that is the landing's
job, as for batches 1 to 4.

Step 2 was written as one change, measured as a whole (0 existing outcomes moved), then split
into three commits by hunk. Each commit was checked out in a scratch worktree (target directory
deleted after) and passed `rustfmt --check` on its files, the touched crates' tests, `control`,
the fuzz gate, and `solid-diff --against` the previous commit. Each moved outcome was read against
legacy (`solid-diff --legacy --filter`, `--dump --legacy`). Where Babel is the reference, the
probe was compiled by the in-repo Babel plugin and by the native addon in every parity mode,
through `__tests__/parity/harness.js`'s `normalize`.

The runtime proofs use Node 26.13 and jsdom 25.0.1 with the workspace's `solid-js` and
`@solidjs/web` builds: browser conditions for the DOM, the server build for `renderToString`.
For a module the base rebuild compiled, "before" is the base's output (an addon built from the
base sources). For a module the base refused, "before" is legacy's output
(`SOLID_COMPILER_PIPELINE=legacy`), which is what `transform` returned for it.

**What the harness changes need.**

- `crates/solid_diff/tests/control.rs`: `intended_change` names the probes whose output differs
  from legacy on purpose: `empty_value` (step 1), `ssr_values` (SSR tasks) and
  `kept_as_written`. `dom-marker-claim-run.tsx` was already listed (batch 2, step 8).
  `dom-attrs-lone-surrogate.tsx` and `universal-condition-fragments.tsx` are legacy's output and
  are not listed.
- `crates/solid_diff/src/passes.rs`: a new verdict, `TsrxPasses`. `transform` with `passes` on a
  TSRX source is now a configuration error, where the chain fails to parse the TSRX as
  TypeScript.
- `crates/solid_fuzz/src/check.rs`, `intended_shape`: the legacy oracle skips child properties
  (`textContent`, `innerText`, `innerHTML`) whose value is a boolean, logical or conditional
  expression. The generator writes them often.
- `crates/solid_fuzz/tests/short.rs`, `KNOWN_LEGACY`: each new probe re-indexes the mutations, so
  the list was re-derived at every commit and at the merge. Each new entry is shrunk into
  `findings/`, and an entry that no longer differs is removed with its file. The shrunk inputs
  differ on classes that are already intended (steps 5, 6, 8, 9, 10, 16, batch 3 steps 2 and 3,
  batch 4). At the head the list is 253, 519, 833, 1201 (step 5), 340 (step 8), 840, 1152, 1218,
  1338, 1392, 1881 (step 9), 706 (step 16), and 1184, 1320, 1372, 1626, 1704 (batch 3, step 3).
  `KNOWN` stays empty.
- `crates/solid_compile/tests/refusals.rs` (new): the paths no `solid-diff` task reaches. These
  are step 15 (no SSR task runs without a memo helper), the TSRX configuration errors (one only
  without the `tsrx` feature), and the internal error's code.
- `crates/solid_semantic/tests/names.rs`: the shadowing test asserts scoping's answers.
- New probes: `dom-child-order-empty-folded.tsx`, `dom-attrs-lone-surrogate.tsx`,
  `ssr-select-written-values.tsx`, `ssr-child-property-forms.tsx`,
  `dom-attrs-object-key-without-text.tsx`, `ssr-component-fragment-arrow-call.tsx`,
  `dom-builtin-type-shadow.tsx`, `dom-show-marked-element.tsx`,
  `universal-condition-fragments.tsx`. The header of `dom-marker-claim-run.tsx` now describes
  its output (same line count).

`solid_plan::traverse`, `order.rs`, both `shape.rs`, `universal::shape`, `crates/solid_legacy`,
`src/` (the host), `.github` and the corpus ledger are not touched.

## Step 1: a value that folds to the empty string is no child

**What changed.** The plan leaves out of an element's children every expression child whose
value folds to the empty string, whether written as a literal (`{""}`) or folded through a
binding (`{blank}` with `const blank = ""`). DOM, hydratable DOM, universal and SSR lowering
therefore see the holes around it as adjacent. This is Babel's model: `transformNode` returns
nothing for an empty static value, and `detectExpressions` skips it (`rendersNothing`). Two facts
keep Babel parity on the other cases:

- `follows_expression` skips a left-out sibling, so the holes on both sides of it form one run.
- `Element::empty_value_at` records where the last left-out value was written. Babel's
  `findLastElement` still counts it as the template's last content, so a child before it keeps
  its closing tag (`<div><span>a</span>{blank}</div>`).

The DOM run no longer needs its empty-value carve-out (`run_end`, `slot_marker`).

**Why.** `{count()}{blank}{"!"}` rendered `!3`. The empty value stayed in the run of holes and
was inserted with no marker. Batch 3 left this as a follow-up: making the empty value a hole
broke Babel parity on `{count()}{""}tail`.

**Outputs moved.** `dom-marker-claim-run.tsx` (a fuzz finding with `` {`${x}`} ``, `x = ""`):
38 outcomes in the DOM and dynamic tasks, and 25 more from its header comment. 73 new (the
probe). Corpus: 0.

**Example** (`jsx/dom`, `dom-child-order-empty-folded.tsx`):

```diff
-	var _el$ = _tmpl$();
-	_$insert(_el$, count, null);
-	_$insert(_el$, blank, null);
+	var _el$ = _tmpl$();
+	var _el$2 = _el$.firstChild;
+	_$insert(_el$, count, _el$2);
```

```diff
-var _tmpl$5 = /* @__PURE__ */ _$template(`<video><c>`);
+var _tmpl$5 = /* @__PURE__ */ _$template(`<video><!><c>`);
```

**Babel parity.** The probe and `dom-marker-claim-run.tsx` now normalize to Babel's output in
every DOM, SSR and universal parity mode, `<div><span>a</span>{blank}</div>` included. In dynamic
mode both compilers report a nesting error (Babel reports a different element first, as before).

**Runtime proof** (jsdom, then `setCount(4); flush()`):

| Input | Before (base) | After |
| --- | --- | --- |
| `<p>{count()}{blank}{"!"}</p>` | `<p>!3</p>` | `<p>3!</p>`, then `<p>4!</p>` |
| `<p>{count()}{blank}<b /></p>` | `<p><b></b>3</p>` | `<p>3<b></b></p>` |
| `<video>{count()}{""}<Other /><i /></video>` | `3<i></i><u>o</u>` | `3<!----><u>o</u><i></i>` |
| `<p>{count()}{blank}{count()}</p>` | `3<!----><!---->3<!---->` | `3<!---->3<!---->` |
| `<div>{count()}{""}tail</div>` | `<div>3tail</div>` | the same |

Legacy's output for the probe throws `ReferenceError: _el$5 is not defined` (batch 2, step 8).

**Hydration.** The hydratable DOM template wrote a marker pair for the empty value
(`<p><!$><!/><!$><!/>!`), while SSR writes one (`<p><!--$-->3<!--/-->!</p>`). It now writes
one (`<p><!$><!/>!`). SSR output does not change. `renderToString` then `hydrate` renders the same
DOM before and after, and the same after `setCount(4)`.

## Step 2: the unreached refusals

Batch 4's doc listed the refusal reasons no input reached. Each one was probed with handwritten
inputs over every coverage task. Some were reachable after all; those now compile to the clean
output, each with a probe. The rest are invariants, and they became the internal compile error.

### 2a: broken invariants are one internal compile error (8ec6d458a)

**The mechanism.** `solid_plan::Unsupported` gains an `internal` flag
(`Unsupported::internal(span, invariant)`). `solid_compile` reports such a refusal as a compile
error, never as a fallback: one place, `refused`, for the precheck, the builder and the
emitters. The error has a new public code, `solid/internal` (`solid_plan::INTERNAL`), and the
message "Internal compiler error (`<invariant>`). Please report this module at
https://github.com/solidjs/solid/issues".

**Reasons that became internal errors** (none is reachable from valid input):

| Reason (old) | Why no input reaches it | Invariant name |
| --- | --- | --- |
| `lone surrogate` (7 JSX-string sites) | a JSX attribute string is source text (UTF-8); only a JS escape makes a lone surrogate | `lone surrogate in a JSX string` |
| `empty spread prop`, `empty component prop` | `a={}` is oxc's parse error | `empty attribute container` |
| `foreign child` (DOM, universal), `SSR foreign element` (2) | dynamic mode makes `PlanNode::Foreign` only from component and fragment children; SSR never | `foreign child of an element` |
| `dynamic class combination` | only static `class` attributes are left when they combine | the same |
| `textarea value` (DOM), `SSR textarea boolean value` | the value is folded or empty before (batch 4) | `textarea value not folded` |
| `DOM marker never declared` (4) | batch 2, step 8 | the same |
| `JSX attribute value not normalized` (4), `Show JSX fallback attribute` | `a=<b />` is normalized before analysis (batch 4) | `JSX attribute value not normalized` |
| `binding the transform may not see` (2) | the fact answers `Unknown` only for an identifier with no reference id | `identifier without a binding answer` |
| `unclassified expression` (2) | the JSX facts classify every expression in a root | the same |
| `Show in an unexpected position` (4), `Show callback` | the Show facts decide the form by position | the same, `lowered Show callback without a body` |

**Reasons that became compiled output or a configuration error:**

- `lone surrogate` in `fold` (`title={"\uD800"}`) was reachable. A string with a lone surrogate
  has no UTF-8 text to fold, so it is written at runtime in every mode. That is legacy's output
  (`dom-attrs-lone-surrogate.tsx` agrees with legacy in every task but the two dynamic dev
  tasks, which are batch 4's step 19).
- `passes on TSRX` is the configuration error "`passes` do not apply to TSRX sources"
  (`solid/configuration`). Legacy's chained path ran `transformLazy` on the TSRX and failed with
  a TypeScript parse error ("Expected a semicolon…").
- `TSRX syntax` (a build without the `tsrx` feature) is a `solid/configuration` error, in
  legacy's words: "TSRX sources require a @solidjs/compiler build with the `tsrx` feature".

### 2b: values written as they are (3105ab5b2)

- **`SSR folded select value`** (reachable: `value={{ a: k }}` on a bound `<select>`, `const k`).
  The object is written as it is (`_$ssrSelect({ a: k })`). Legacy folded it (`{ a: 1 }`), which
  gives the same value.
- **`SSR function hole in a select`** (reachable). The refusal only guarded the shape mirror,
  which already describes the unwrapped `_$ssrIn` thunk. The output is Babel's and legacy's.
- **`SSR boolean child property`** (reachable: `textContent={true}`). SSR writes no content, as
  for a boolean child. Legacy wrote `_$escape(true)`, which renders nothing.
- **`SSR hydratable textContent`** (reachable: `textContent={c() ? "a" : "b"}`, hydratable). The
  text node's `value || " "` is written whole, as a thunk. That is Babel's own reading for a
  conditional. For a logical value Babel lowers the `&&` inside (`(_c$() ? b() : a()) || " "`);
  see Decisions.
- **`SSR object key without text`** (reachable: `class={{ 1n: true }}`, `style={{ "\uD800": … }}`).
  The object is written whole for the runtime (`_$ssrClassName`, `_$ssrStyle`), as with a spread.
  The DOM had the same quirk without a refusal: its class split dropped a BigInt key. It now
  leaves such an object whole too (`_$className`).
- **`SSR one child without a memo`, simplification step 15** (reachable only with
  `memoWrapper: false`, which no `solid-diff` SSR task runs). The getter of one wrapped child
  returns it as written: the child is a thunk, and the getter takes the thunk's body. The shape
  mirror already described this.
- **`fragment of a called arrow`** (reachable: `<C><>{/*@static*/ (() => {…})()}</></C>`). SSR
  splits only the ref setup it builds (a component's call) out of its arrow, as its shape already
  said. A written call is returned as it is. The DOM and universal emitters already did this;
  legacy split the written call in every mode.

**Example diffs** (against legacy):

```diff
 // jsx/dom, dom-attrs-object-key-without-text.tsx
-_$effect(() => !!c(), (_v$) => {
-	_el$.classList.toggle("b", _v$);
+_$effect(() => ({
+	1n: true,
+	b: c()
+}), (_v$, _$p) => {
+	_$className(_el$, _v$, _$p);
 });
```

```diff
 // jsx/ssr, ssr-component-fragment-arrow-call.tsx
 export const a = C({ get children() {
-	const v = 1;
-	/*@static*/ return v;
+	/*@static*/ return (() => {
+		const v = 1;
+		return v;
+	})();
 } });
```

**Runtime proofs** (`renderToString`; DOM in jsdom):

| Input | Before (legacy) | After |
| --- | --- | --- |
| `<div class={{ 1n: true, b: c() }} />` (SSR) | `<div class="b">` | `<div class="1 b">` |
| the same (DOM) | `<div class="b">` | `<div class="1 b">` |
| `<C> ⏎ {foo(() => b)}</C>`, `memoWrapper: false` (SSR) | `B` | `foo:B` |
| select object, select function child, `textContent={true}`, `innerHTML={false}`, hydratable conditional and logical `textContent`, the written arrow call | identical renders, before and after | |

### 2c: scoping, a marked `<Show>`, universal fragment conditions (6817012ce)

- **`built-in the transform may see as shadowed`, simplification step 11.** Scoping answers. A
  tag spelled like a built-in shadows it when its reference resolves to a value (a variable,
  function, class, value import, enum or instantiated namespace). It does not when the reference
  resolves to nothing or to a type alone (`import type { For }`, an interface).
  `Shadowing::Unknown` is gone. Legacy registered the type-only import, so it wrote `<For>` bare
  and its import was erased. It did not register enums or namespaces.
- **`static marker on a Show`** (reachable: `/*@static*/ <Show when={a()}>`). The Show facts keep
  the component, the same rule as batch 4's for markers before `when` or the body: the lowered
  ternary would read `when` once. The plan's check is now an invariant (`static marker on a
  lowered Show`).
- **`fragment in a condition test`** (reachable in universal and dynamic output). A test holding
  a fragment is as reactive as the value the fragment lowers to. It is decided the way a branch
  is: the fragment itself through `lowered_fragment_dynamic`, a nested one through
  `nested_fragment_dynamic`, and anywhere else it is a value of its own, so it is reactive.
- **`JSX in a fragment of a condition branch`, `callee of a fragment child in a condition
  branch`** (reachable with `memoWrapper: false`, `jsx/universal/memo-wrapper-off`). Without a
  memo helper, the child holding JSX is a thunk, a function, so it is not reactive. A plain
  zero-argument call's callee is read as it is (Babel's rule: not a call or a member), and is as
  reactive as the callee.

**Example diff** (`jsx/dom`, `dom-builtin-type-shadow.tsx`, against legacy):

```diff
-import { Switch as _$Switch } from "@solidjs/web";
-import { Dynamic as _$Dynamic } from "@solidjs/web";
+import { For as _$For } from "@solidjs/web";
 …
-export const list = _$createComponent(For, {
+export const list = _$createComponent(_$For, {
 …
-export const choice = _$createComponent(_$Switch, {});
-export const dynamic = _$createComponent(_$Dynamic, {});
+export const choice = _$createComponent(Switch, {});
+export const dynamic = _$createComponent(Dynamic, {});
```

**Runtime proofs.** `import type { For } from "solid-js"` and
`<ul><For each={["a", "b"]}>{(item) => <li>{item}</li>}</For></ul>` (jsdom). Before:
`ReferenceError: For is not defined` at load (the type import is erased). After:
`<ul><li>a</li><li>b</li></ul>`. The marked `<Show>` placed in an element renders the same
before and after (`<main></main>`, then `<main>root</main>` after `setOn(true)`). Legacy's
ternary was behind a memo, which the marker did not reach. `universal-condition-fragments.tsx`
is legacy's output in every task.

## Coverage at the end

`solid-diff --coverage --why` on the head lists fallbacks under batch 5's reasons only, on its
seven probes: `JSX in a class inside a root` 53 (`dom-nested-class.tsx`), `function in a computed
method key` 53 (`dom-this-computed-key.tsx`), `a root whose value is a root as written` 43
(`dom-show-body-root.tsx`, `ssr-root-value-root.tsx`), `fragment inside a condition branch` 16
(`universal-conditions-deep-object.tsx`), `JSX dropped from the output` 10
(`dom-nested-class-fields.tsx`, `universal-this-tags.tsx`). No corpus input, fixture, example,
`packages/web/test` file or new probe falls back.

In the code, the refusals left (`Unsupported::new`) are batch 5's: the `order.rs` walk artifacts
(`output shape mismatch`, `this capture left unplaced`, `unplanned root`, `JSX dropped from the
output`, `a root whose value is a root as written`, `JSX in a copied expression`, `JSX in a
generated declaration`, `function in a computed method key`), the plan guards of the same walk
(`JSX in a declaration pattern`, `JSX in a class property key` in the builder and the precheck,
`JSX in a class property arrow`, `JSX in a class inside a root`, `this as a nested root's own
tag`), and `fragment inside a condition branch` (the universal shape). Every other site is
`Unsupported::internal`.

## After batch 5: can the host's legacy fallback go?

**Yes, for `transform`.** It is the only export that falls back. `transformDirectives`,
`transformLazy`, `transformRefresh` and `transformSourceNames` call legacy only under
`SOLID_COMPILER_PIPELINE=legacy|both`. Once batch 5 deletes the sites above, no
`Unsupported::new` is left, so `Transformed::Unsupported` has no producer: an internal error is
a compile error already. The fallback branch in `src/exports.rs` (`transform_or_reason`, the
`chained` legacy path for refused modules), the refusal half of `src/stats.rs`, and
`Transformed::Unsupported` itself can then go. They would be dead code.

That is not all of `legacy-removal.md` step 6. The `legacy`/`both` routing, `src/legacy.rs`, the
Rust API re-exports in `src/lib.rs` (`compile`, `compile_program`, `CompileOptions`, …, and
`project_tsrx_for_typecheck`, whose error type is legacy's), the JS side and the docs remain.
Each needs its own decision (the Rust API has no rebuilt equivalent yet). Step 7 (deleting the
crate) follows.

## Decisions for the reviewer

1. **New public code `solid/internal`.** One code for every broken invariant, with the invariant
   named in the message. The configuration errors reuse `solid/configuration`.
2. **A hydratable `textContent` with a logical value** is written as one thunk:
   `() => _$escape(a() && b() || " ")`. Babel lowers the `&&` inside it:
   `(_c$() ? b() : a()) || " "` with a memo. On the server the memo buys nothing (one render, the
   same value). Matching Babel needs the text node's condition form in `shape.rs`, which batch 5
   deletes. After batch 5 it is a few lines in `build.rs`, if Babel parity is wanted there.
3. **A class object with a BigInt key** is written whole in the DOM (`_$className`), where Babel
   writes the static class into the template (`<div class=1>`). The render is the same
   (`class="1 b"`). Legacy dropped the key in both modes, and the SSR (now `_$ssrClassName`)
   agrees with the DOM.
4. **A marked `<Show>` keeps the component.** Babel lowers it and marks the ternary, so it would
   read `when` once. This extends batch 4's rule.
5. **Step 1 adds `Element::empty_value_at`.** It is a plan fact that exists only for Babel's
   `findLastElement`, which still counts a left-out empty value. Without it, the closing tag of
   a child before a trailing empty value would be omitted, a template-only difference from
   Babel with the same render.

## Not in this batch

- Batch 5's reasons, above.
- `legacy-removal.md` is not updated. Its step 3 row still describes batch 4's state; step 3's
  gate is now met except for batch 5.
- Open simplification steps that clear no refusal: 17, 20, 21, 23 (the global rule), 24, 25, and
  26 (batch 5).

## Full suites

On the batch head, with `CARGO_BUILD_JOBS=6`:

| Suite | Result |
| --- | --- |
| `cargo test --workspace` | 179 passed, 0 failed |
| `--exclude solid_diff --no-default-features` | 140 passed, 0 failed |
| `--exclude solid_diff --no-default-features --features tsrx` | 183 passed, 0 failed |
| `cargo clippy --workspace -- -D warnings` | clean (after 62c75e310's step-1 fix, `Option::replace`) |
| vitest, native release build | 7,560 passed, 3 skipped, 0 failed. The ledger (`corpus.test.js`) does not move: 0 cells |
| `cargo test -p solid_fuzz` (seed 0x5eed) | passes; `KNOWN` is empty, `KNOWN_LEGACY` as listed above |

Not run: CodSpeed. Step 1 adds one comparison per expression child in the plan. Step 2 changes
no hot path (the refusal checks it deletes were each a single comparison). Neither was measured
against `main` (`no-perf-regression`).
