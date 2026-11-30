# Simplification, batch 1: six intended output changes

Branch `rebuild-simplify-1`, from `rebuild-13-cutover` (afcfaa98d). It holds six steps of
`simplification.md`, in that document's order, one commit each:

| Step | Commit | What | Outputs moved (solid-diff) | Corpus ledger |
| --- | --- | --- | --- | --- |
| 1 (issue 10) | fc8d6cbaa | TSRX keeps its spans without a source map | 550 fields, 38 TSRX inputs | 0 |
| 2 (issue 09) | da0915faa | TSRX built-in shadowing by reference, not span start | 151 fields, 4 TSRX inputs | 0 |
| 5 | f642c5595 | the first compile error stops the walk | 128 `error` fields, 6 probes | 0 |
| 6 (issue 07) | 3661e3c26 | a fragment class arrow's `this` capture goes in the arrow | 58 fields, 2 probes | 0 |
| 16 (issue 08) | ce3b8bf44 | SSR statement temps are declared where the root reads them | 205 fields, 17 inputs (1 corpus file) | 3 cells, 1 file |
| 18 | 6b54c62f7 | dynamic mode: `_$name2` only where the DOM shares the name | 863 fields, 146 inputs | 0 |

Each step deletes the code that reproduced the quirk, or the refusal that guarded it, and adds
no compatibility layer. Five of the six fix code that legacy gets wrong: four crashes
(ReferenceError) and one ignored `/*@static*/`. The batch removes 78 fallbacks to legacy under `jsx/dom`
(and under `jsx/universal` and `jsx/dynamic`) and 91 under `jsx/ssr` (`--coverage`), and five
refusal reasons from the code: `TSRX without a source map`, `TSRX built-in shadowed at
offset 0`, `this in a fragment class arrow`, `SSR setup a function body takes`,
`SSR setup another root may take`.

Not in this batch: steps 3, 4, 7-12, 15, 17, 19-28 (open), and the steps that need a public-API
decision first (end of this document).

## How it was measured

**The comparison.** On this branch `solid-diff --record` and `--against` still record
**legacy** (`crates/solid_diff/src/main.rs:391, 399`). Switching them to the rebuild is
`legacy-removal.md` §4.1, work in `crates/solid_diff` that another branch is doing. A snapshot
recorded that way can only show that legacy did not move. It did not: `--record` before step 1,
then `--against` after step 18, gives 1,159 moved outcomes on 21 inputs, and every one of those
is a probe this batch adds or whose header comment it edits. What the review needs
is the in-process comparison, legacy against the rebuild (`solid-diff` with no flag). It was
0 differences on the base (gate 1 of the cutover: 5,615 inputs × 84 tasks, 358,856
comparisons). Legacy is fixed, so after each step the differences are exactly the outcomes the
batch has moved so far. A step's own effect is the set of (task, field, input) differences
that are new after it. Every count below is that set, and no step made an earlier difference
go away.

**Per step:** solid-diff (moved outcomes, by task and field, read one by one where few, or
checked mechanically where many), `--coverage`, `--facts`, the fuzz gate
(`cargo test -p solid_fuzz`, seed 0x5eed, 2,000 iterations), the crate tests, and for each crash
fixed, the issue draft's reproduction compiled and run (Node 26, jsdom 25, the workspace's
`solid-js` and `@solidjs/web` builds) through `SOLID_COMPILER_PIPELINE=legacy` (before: every
one of these modules fell back to legacy on the base) and the default pipeline (after). The
corpus ledger was run read-only (`node scripts/corpus.mjs run`) after steps 5, 6, 16 and 18, and
nothing was written to it.

**`--facts`** stays at 0 disagreed and 0 unanswered through the batch. Two numbers change:
the new JSX probe of step 6 adds 21 questions (all agreed), and step 16 brings 10 more objects
under the hoisted-props comparison, since modules it no longer refuses get compiled (19 modules
refused, from 28), all agreeing.

**Coverage** (`solid-diff --coverage`, fallbacks by first reason):

| Task | Before | After | Reasons gone |
| --- | --- | --- | --- |
| `jsx/dom` | 111 | 33 | `TSRX without a source map` 77, `this in a fragment class arrow` 1 |
| `jsx/ssr` | 127 | 36 | the same two, `SSR setup a function body takes` 11, `SSR setup another root may take` 3 |
| `jsx/universal` | 105 | 27 | `TSRX without a source map` 77, `this in a fragment class arrow` 1 |
| `jsx/dynamic` | 110 | 32 | the same |

One SSR module, the probe `universal-this-tags.tsx`, was refused for an issue-08 reason and is
now refused for the class-D reason `JSX dropped from the output`, so `jsx/ssr` counts 2 of
those, up from 1. It stays on legacy, and its output does not move.

**What the harness changes need.** The checks that hold the rebuild to legacy byte for byte
fail on purpose now. Each step adjusts them only as far as it must:

- `crates/solid_diff/tests/control.rs`: one function, `intended_change(task, input)`, names
  each step's moved outcomes (by input kind and task for step 1, by probe name for the others).
  The equality assertions skip exactly those, and error parity leaves them out. The test of
  the TSRX probes also checks that the rebuild's TSRX output does not depend on `sourceMap`.
  The refusal assertions of the removed reasons now assert that these inputs compile.
- `crates/solid_fuzz/tests/short.rs`, `KNOWN`: iteration 603 (step 5) and 706 (step 16), each
  shrunk into `findings/`. Adding a JSX probe changes the mutation seeds, so after step 6 the
  step-5 iterations moved from 349, 1081 and 1529 to 603 (one of them, the same shape as 349).
- `crates/solid_fuzz/src/check.rs`, `unintended`: step 18's rename shows on dozens of
  iterations, so the oracle accepts exactly that rename on `jsx/dynamic*` tasks (and the map of
  a task whose code differs only by it) instead of listing them.
- New probes: `tsrx-shadow-prop-tag.tsrx`, `tsrx-shadow-own-switch.tsrx` (issue 09's two forms),
  `dom-this-fragment-arrows-method.tsx` (issue 07's two arrows and a method). The header comments
  of the probes that pinned legacy's behavior now describe the new behavior, keeping their line
  counts so that no position moves.

`crates/solid_diff/src`, `src/` (host) and `crates/solid_legacy` are not touched.
`crates/solid_diff/tests/control.rs` and `probes/` are, which the branch doing legacy removal
should expect when it merges.

## Step 1: TSRX keeps its spans without a source map (issue 10)

**What changed.** `solid_compile::transform_tsrx` no longer refuses TSRX without `sourceMap`.
The rebuild's TSRX tree always keeps authored spans and clears only generated, empty ones
(`solid_syntax::tsrx::lower`, `clear_generated_spans(…, true)`). Its output is now the same with
and without a source map, except for the map itself.

**Why.** Legacy zeroes every span of the lowered tree without a source map
(`AllSpanClearer`). `/*@static*/` markers are then ignored, comments are dropped (including
`webpackChunkName` and `@vite-ignore`), and dev `loc` and error positions say `1:1`.
`AllSpanClearer` stays in `solid_tsrx`, since only legacy calls it, and goes with legacy
(`legacy-removal.md` step 7).

**Outputs moved.** 550 fields on 38 TSRX inputs (16 probes, 22 Babel TSRX fixtures): 481 `code`
and 69 `error` fields. They move in every task without a source map: 10 per `jsx/dom` variant
task (9 in `static-marker` and `validate-off`), 38 in `jsx/dom/dev`, `jsx/dom/source-names` and
`jsx/dom-hydratable-dev` (dev `loc`s), 10 per `jsx/ssr` variant (23 in `dev` and both
`source-names`), 8 per `jsx/universal` variant (7 in `static-marker`), and 8-10 per
`jsx/dynamic` task. No source-map task moves. The other 39 of the 77 refused inputs compile to
exactly legacy's no-map output (no comment, marker, `loc` or error position in them), and the
frontend's errors do not move. The two `error` inputs are `tsrx-transform-error.tsrx` and
`tsrx-transform-error-markup.tsrx`. Corpus ledger: 0 (it holds no TSRX). A script over all 77
TSRX inputs × {dom, ssr, universal} × {dev, not} compares `sourceMap: false` with `true` through
the native addon: equal everywhere except the two shadowing probes, which step 2 resolves.

**Example diffs** (legacy, then the rebuild, `jsx/dom/dev`):

```diff
 var _tmpl$2 = /* @__PURE__ */ _$template(`<p>`);
+// Dev locations of authored elements and components, and of the generated `Show` and `For`.
 import { Comp } from "./comp";
-	_$insert(_el$, _$createComponent(Comp, { a: 1 }, "Comp", "tsrx-dev-locations.tsrx:1:1"), _el$2);
+	_$insert(_el$, _$createComponent(Comp, { a: 1 }, "Comp", "tsrx-dev-locations.tsrx:6:5"), _el$2);
```

```diff
-	_$insert(_el$, () => {
-		return props.x;
-	}, _el$2, undefined, {
-		name: "div.children",
-		loc: "tsrx-static-markers.tsrx:1:1"
-	});
+	_$insert(
+		_el$,
+		/*@static*/
+		props.x,
+		_el$2
+	);
```

```diff
-`classList` on <div> was removed in Solid 2.0. Use `class` with an object or array instead: … (1:1)
+`classList` on <div> was removed in Solid 2.0. Use `class` with an object or array instead: … (5:10)
```

**Risk.** Low. `@solidjs/vite-plugin` always passes `sourceMap: true`, so Vite builds already had
this output. Direct callers of `transform` now get it too.

**Runtime proof.** Issue 10 case 1 (`render(() => @{ <p>{/*@static*/ count()}</p> })`,
`setCount(5); flush()`), `generate: "dom", dev: true`, no source map: before `<p>5</p>` (the
marker ignored, the hole reactive), after `<p>0</p>` (read once, as marked).

## Step 2: TSRX built-in shadowing by reference (issue 09)

**What changed.** `solid_syntax::tsrx::shares_shadowed_start` and the `TSRX built-in shadowed at
offset 0` refusal are deleted. Whether a tag is shadowed is already decided per tag reference
through scoping (`solid_semantic::shadowing`), so a binding shadows a built-in only where it is
in scope.

**Why.** Legacy records a shadowed tag by its span start. Every tag the TSRX lowering generates
starts at 0, so one local `For`, `Show` or `Switch` used as a tag in one function makes the
generated tags of every other function bare and unimported.

**Outputs moved.** 151 fields on 4 TSRX inputs: the two existing shadowing probes, and the two
new probes with issue 09's forms. That is 145 `code` and 6 `map` fields, about 3 per task across
51 tasks, source-map tasks included (issue 09's second form needs a source map). Corpus
ledger: 0.

**Example diffs** (`tsrx-shadow-prop-tag.tsrx`, `jsx/dom`: `A` takes a `For` prop, `B` uses
`@for` and `@switch`):

```diff
 import { createComponent as _$createComponent } from "@solidjs/web";
+import { For as _$For } from "@solidjs/web";
+import { Switch as _$Switch } from "@solidjs/web";
+import { Match as _$Match } from "@solidjs/web";
@@
-	_$insert(_el$2, _$createComponent(For, {
+	_$insert(_el$2, _$createComponent(_$For, {
@@
-	_$insert(_el$2, _$createComponent(Switch, {
+	_$insert(_el$2, _$createComponent(_$Switch, {
@@
-			return _$createComponent(Match, {
+			return _$createComponent(_$Match, {
```

`tsrx-shadow-own-switch.tsrx`, `jsx/ssr/source-map` (`A`'s own `@switch` keeps the `Switch` prop
in scope there, `B` imports the built-in):

```diff
 import { Match as _$Match } from "@solidjs/web";
+import { Switch as _$Switch } from "@solidjs/web";
@@
 export function B({ mode }) {
-	var _v$2 = _$escape(Switch(new _P$4(mode)));
+	var _v$2 = _$escape(_$Switch(new _P$4(mode)));
```

**Risk.** Low. Only TSRX modules that bind a built-in's name move.

**Runtime proof.** Issue 09, form 1 (`generate: "dom"`, no source map, jsdom): before
`ReferenceError: For is not defined`, after `<ul><li>a</li><li>b</li></ul>`. Form 2
(`generate: "ssr"`, `sourceMap: true`, `renderToString`): before `ReferenceError: Switch is not
defined`, after `<div><p>a</p></div>`.

## Step 5: the first compile error stops the walk

**What changed.** `State::lower_after_error`, the `Plans::lowered_after_error` flag (and the
builder's `class_field_root`) and `RootLowering::recorded` (with the universal inline walk's
`record`) are deleted. In every mode, the first compile error in lowering order stops the walk.

**Why.** Legacy's DOM and universal transforms record some errors and keep lowering, then report
the last one. That happens after a root in a declaration fails, after a class property root
fails (DOM), and after a root lowered inline fails (universal). SSR, and every other place,
already stopped at the first. The doc's better option, reporting every error as a
`Diagnostic`, needs a result field for several errors (public API), so the batch does the
first-error part only.

**Outputs moved.** 128 `error` fields on the 6 probes that pinned this
(`dom-error-call-declarator`, `-last-class-field`, `-last-declarator`, `-wrapped-declarator`,
`dynamic-error-declarators`, `dynamic-error-inline-then-own`): 4 per task in every `jsx/dom*`
and `jsx/dynamic*` task and in `vite/client-dev`. No `code` or `map` field moves, and no SSR or
universal task moves. Corpus ledger: 0.

**Example diffs** (`error`, `jsx/dom`):

```diff
 export const a = <div classList={{ a: 1 }} />, b = <span />,
   c = <i classList={{ c: 1 }} /> as any, d = <b classList={{ d: 1 }} />;
-`classList` on <b> was removed in Solid 2.0. … (6:10)
+`classList` on <div> was removed in Solid 2.0. … (3:23)
```

```diff
 <view s={<div classList={{ a: 1 }} />} …>{<b classList={{ b: 1 }} />}<span /></view>   (jsx/dynamic)
-<span> is not supported in <view>.
+`classList` on <div> was removed in Solid 2.0. … (4:17)
```

**Risk.** Low. Only the error text changes, and only for modules with two or more errors.

**Runtime proof.** Not a crash fix. The error message points at the first error in the
source.

## Step 6: a fragment class arrow's `this` capture goes in the arrow (issue 07)

**What changed.** The `this in a fragment class arrow` refusal and `Builder::class_arrow_fragments`
are deleted. The traversal already lowers a fragment arrow's root while the deferred walk is
inside the arrow, so the capture is placed at the arrow's top:
`f = () => { const _self$ = this; return [...]; }`, the Babel plugin's output. Fragment arrows
without `this` keep their output (their numbering after the class is step 26's).

**Why.** Legacy's DOM `lower_class_field_value` takes the pending capture only for an element
body. `_self$` is then never declared (ReferenceError), or it is declared in a later, unrelated
method.

**Outputs moved.** 58 fields on 2 probes: `dom-this-fragment-arrow.tsx` and the new
`dom-this-fragment-arrows-method.tsx`, 2 per `jsx/dom*` task, with the maps of
`jsx/dom/source-map` and `vite/client-dev`. SSR, universal and dynamic output do not move:
legacy is right there, and the rebuild matches it. Corpus ledger: 0.

**Example diff** (`dom-this-fragment-arrows-method.tsx`, `jsx/dom`, `two` alike). Legacy's two
arrows read the `_self$` that only `three()` declares:

```diff
 export class A {
-	one = () => [(() => {
-		var _el$2 = _tmpl$2();
-		_$insert(_el$2, () => {
-			return _self$.a;
-		});
-		return _el$2;
-	})(), _tmpl$3()];
+	one = () => {
+		const _self$2 = this;
+		return [(() => {
+			var _el$2 = _tmpl$2();
+			_$insert(_el$2, () => {
+				return _self$2.a;
+			});
+			return _el$2;
+		})(), _tmpl$3()];
+	};
```

`three() { const _self$ = this; … }` is unchanged. In `class A { e = () => <div>{this.x}</div>;
f = () => <>{this.y}</>; h = () => <div>{y}</div>; }`, legacy also declared `f`'s capture at the
top of `h`, which has no `this`. The rebuild gives `h` no capture.

**Risk.** Low. It fixes a crash. A module whose method had received a stray capture loses it.

**Runtime proof.** Issue 07's TodoList (`View = () => (<>…{this.title}…<For each={this.todos}>…
<button onClick={() => this.add("New todo")}>…</>)`, jsdom, a click, `flush()`): before
`ReferenceError: _self$ is not defined`, after
`<h2>Groceries</h2><ul><li>New todo</li></ul><button>Add</button>`. The minimal
`class A { f = () => <>{this}</>; }`: before `ReferenceError`, after `new A().f()` returns the
instance.

## Step 16: SSR statement temps are declared where the root reads them (issue 08)

**What changed.** The refusals `SSR setup a function body takes` and `SSR setup another root may
take` are deleted, together with what fed them: `RootSite::VarInit::{function_follows,
jsx_beside, elements_beside}`, `AttrSlot::Write::{function_body, jsx}`, the SSR emitter's
`inline_function` plumbing and `Lowering::root`, and the traversal's `stolen` check with its
`wrapped_statements`. A statement root's temps are one `var` before its statement. A root
wrapped in its module-level `this` capture arrow keeps its temps inside that arrow, where the
capture is declared.

Two bugs that only these modules reach, which the refusals had hidden, are fixed in the same
commit. Without the first fix, two probes printed raw JSX.

- The SSR splicer did not walk the declarators it splits off before a root's temps
  (`solid_passes::jsx::ssr::var_inits`). A TypeScript-wrapped root in them,
  `const a = <div>{x}</div> as any, b = <p>{y}</p>;`, was printed as written. It now walks them,
  as the DOM splicer does.
- SSR's deferred walk now goes over a split declaration's declarators in source order, so
  template numbering stays legacy's (`universal-declarators.tsx` had `_tmpl$5`/`_tmpl$6`
  swapped).

**Why.** Legacy's SSR `process_statements` shares one pending list. A function body that its
walk enters before the outer statement is done takes the outer root's `var _v$`. Such a body can
be a later declarator's arrow or method, a function written in place in the root's own
attribute (an `onclick` handler), a component getter or another root's thunk in the same
statement, or a module-level capture arrow. The root then throws a ReferenceError in
`renderToString`.

**Outputs moved.** 205 fields (147 `code`, 58 `map`) on 17 inputs, all in SSR tasks: 12 in each
`jsx/ssr` variant, 17 in `jsx/ssr-hydratable`, 24 or 34 in the source-map tasks, 34 in
`vite/ssr`. Sixteen of the inputs are probes. The seventeenth is a real corpus file,
solid-primitives `packages/date/dev/lib.tsx`. Every moved output was legacy reading a temp
declared somewhere it cannot see. The one exception is a `_ref$` nothing reads (the `D`
function of `ssr-stolen-setup-marked-attribute.tsx`, step 22's quirk). **Corpus ledger:** 3
cells of that file, `jsx/ssr`, `jsx/ssr-hydratable` and `vite/ssr`, plus its Babel verdict,
which goes from `~~~DD~~` to `~~~~~~~`: the rebuild now agrees with Babel on those tasks.
Reported, not committed:

```
solid-primitives: … — 4 moved
  jsx/ssr                packages/date/dev/lib.tsx   dc47e231c1 -> 2134bd8cd0
  jsx/ssr-hydratable     packages/date/dev/lib.tsx   5b23ceaf39 -> 0cae2e922e
  vite/ssr               packages/date/dev/lib.tsx   5b23ceaf39/d5a476d04f -> 0cae2e922e/76a7dfb8a3
  babel                  packages/date/dev/lib.tsx   ~~~DD~~ -> ~~~~~~~
```

**Example diffs** (`jsx/ssr`). The corpus file:

```diff
 	createEventListener(window, "mouseup", () => setDragging(false));
+	var _ref$ = bar, _v$ = () => {
+		return _$ssrStyleProperty("transform:", `translateX(${_$escape(left() ?? 0 - 2, true)}px)`);
+	};
 	return _$ssr(_tmpl$, _v$, _$ssrAttribute("onmousedown", (e) => {
-		var _ref$ = bar, _v$ = () => {
-			return _$ssrStyleProperty("transform:", `translateX(${_$escape(left() ?? 0 - 2, true)}px)`);
-		};
 		setPageX(e.pageX);
```

`ssr-holes-stolen-setup.tsx`, issue 08's first form:

```diff
 export function later() {
+	var _v$ = _$escape(x);
 	const a = _$ssr(_tmpl$, _v$), b = () => {
-		var _v$ = _$escape(x);
 		foo();
```

`ssr-stolen-setup-capture-later.tsx`, module level, a `this` capture arrow:

```diff
 	var _v$ = _$escape(_self$);
-	var _v$2 = _$escape(s);
 	const _self$ = this;
 	return _$ssr(_tmpl$, _v$);
-})(), f = _$ssr(_tmpl$2, _v$2);
+})();
+var _v$2 = _$escape(s);
+let f = _$ssr(_tmpl$2, _v$2);
```

**Risk.** Medium-low, as the doc says. Hydration keys (`_$ssrHydrationKey()` temps) are now
evaluated where the statement runs, not inside a function. Every moved module threw before, so
no working hydration output changes. The hoisted-props comparison in `--facts` covers 10 more
objects and agrees on all of them.

**Runtime proof.** Issue 08's three forms, `generate: "ssr"`, `renderToString`:

| Form | Before | After |
| --- | --- | --- |
| `const title = <h1>{props.title}</h1>, onSave = () => { … };` | `ReferenceError: _v$ is not defined` | `<section><h1>Hello</h1></section>` |
| `…, badge = <Badge label={props.label()} />;` | `ReferenceError: _v$2 is not defined` | `<section><h1>Hello</h1><i>new</i></section>` |
| `const a = <div>{props.x}</div>, b = foo(<div>{props.y()}</div>);` | `ReferenceError: _v$ is not defined` | `<div>X</div><div>Y</div>` |

With `hydratable: true` the three render too (`<section _hk=2><h1 _hk=0>Hello</h1></section>`, …).

## Step 18: dynamic mode suffixes only the names the DOM shares

**What changed.** `DomEmitter::helper_import` suffixes a universal renderer helper `2` only when
the DOM's `HELPERS` has a helper of that name: `insert`, `spread`, `ref`. The universal builder
writes `_$createElement`, `_$createTextNode`, `_$insertNode` and `_$setProp` without the suffix.

**Why.** Legacy suffixes every universal renderer helper in dynamic mode, whether or not a DOM
helper of that name exists. The doc describes a fuller form: one imports table, locals from
`Names::fresh`, and a suffix only when both renderers import the name in this module. That
would make a local depend on which renderer asks first, and the locals are written while each
root is laid out. The fixed rule is local to the emitter, deterministic, and gives the same
names in every module that uses both `insert`s. **Review point:** if the fuller per-module form
is wanted, it is a follow-up.

**Outputs moved.** 863 fields on 146 inputs (57 probes, 50 Babel fixtures, 39 corpus files),
only in the `jsx/dynamic*` tasks: 144 or 145 in each of `jsx/dynamic`, `-hydratable`,
`-hydratable-dev` and `renderer-module-default`, and 285 in `jsx/dynamic/source-map` (code and
map). A script checked every moved `jsx/dynamic` and `jsx/dynamic-hydratable` code field: it is
legacy's code with those four `2`s removed, and nothing else differs. The two exceptions are a
TSRX probe's no-map outputs, which differ since step 1. Its source-map output, new in this
step, is the pure rename. **Corpus ledger:** 0. The ledger's `jsx/dynamic` task routes every
HTML tag to the DOM renderer (`corpus/lib.js`), so corpus files hold no universal element there.
solid-diff's dynamic tasks route fewer tags. **Fixture suite:** the recorded Oxc outputs
`__tests__/fixtures/dynamic/attributeExpressions/output.js` and `hybrid/output.js` are
regenerated with the suite's own switch (`UPDATE_OXC_FIXTURES=1`). That is 32 lines, all the
same rename. They are the compiler's own expected outputs, not the corpus ledger, and they are
committed with the step.

**Example diff** (corvu `packages/otp-field/src/Input.tsx`, `jsx/dynamic`):

```diff
-import { insertNode as _$insertNode2 } from "r-custom";
-import { createElement as _$createElement2 } from "r-custom";
+import { insertNode as _$insertNode } from "r-custom";
+import { createElement as _$createElement } from "r-custom";
@@
-			var _el$ = _$createElement2("noscript");
-			var _el$2 = _$createElement2("style");
-			_$insertNode2(_el$, _el$2);
+			var _el$ = _$createElement("noscript");
+			var _el$2 = _$createElement("style");
+			_$insertNode(_el$, _el$2);
```

`hybrid/output.js` keeps `_$spread2` and `_$insert2`, which collide with the DOM's, and drops the
suffix from the others:

```diff
 import { spread as _$spread2 } from "r-custom";
 import { insert as _$insert2 } from "r-custom";
-import { insertNode as _$insertNode2 } from "r-custom";
-import { setProp as _$setProp2 } from "r-custom";
+import { insertNode as _$insertNode } from "r-custom";
+import { setProp as _$setProp } from "r-custom";
```

**Risk.** Low. Only local names change. A user binding named `_$createElement` could collide,
exactly as one named `_$insert` already can with any helper.

**Runtime proof.** Not a crash fix. The renamed imports and calls match (checked as above).

## Skipped: the steps that need a decision first

| Step | Why it waits |
| --- | --- |
| 13. Module declarations outside the module top | the clean form is a new compile error with a diagnostic code (public surface) |
| 14. Optional member refs | a new diagnostic code (public surface) |
| 22. SSR `_ref$` temps nothing reads | refs stop being evaluated on the server, a behavior change that needs a decision and a changeset |
| Feature-cost proof, the `passes` option | a new `transform` option (public API, `types.d.ts`) |
| Step 5's fuller form, every error as a `Diagnostic` | needs a result field for several errors (public API). The batch lands the first-error part |

## Full suites

On the batch head 6b54c62f7, with `CARGO_BUILD_JOBS=6`:

| Suite | Result |
| --- | --- |
| `cargo test --workspace` | 167 passed, 0 failed |
| `--exclude solid_diff --no-default-features` | 135 passed, 0 failed |
| `--exclude solid_diff --no-default-features --features tsrx` | 179 passed, 0 failed |
| `cargo clippy --workspace -- -D warnings` | clean |
| vitest, native release build | 7,458 passed, 10 skipped, 1 failed: the corpus ledger's solid-primitives source, which shows the three moved step-16 cells listed above. The ledger is not updated. |
| `cargo test -p solid_fuzz` (seed 0x5eed) | passes, `KNOWN` = 603 (step 5), 706 (step 16) |
| `solid-diff --facts` | 0 disagreed, 0 unanswered |

The workspace test runs count one fewer than the cutover's gate 8 (168 and 180) in the two runs
that build TSRX: step 2 deletes the test of the deleted `shares_shadowed_start`. The
`take_kinds` dead-code warning is in `solid_legacy`, which this batch does not touch.

`__tests__/pipeline-routing.test.js` asserts that `SOLID_COMPILER_PIPELINE=legacy` and `both`
return the default's results. Step 18 makes the dynamic mode differ on purpose. The test now
compares `legacy` with the default modulo that rename, and expects `both` to report its
mismatch there. `both` is meant to fail where the two compilers differ, until legacy-removal
step 2 retires it in the host.
