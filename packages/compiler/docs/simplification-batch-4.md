# Simplification, batch 4: clearing the refusals

Branch `rebuild-simplify-4`, from `rebuild-17-passes-landed` (d9f15322a), with
`rebuild-18-simplify3-landed` (e9939c399, batch 3, snapshot S3.1) merged in at 78e735b91. The
batch makes the rebuild compile what it still refused, with the clean behavior or a compile
error. It does not mimic legacy. There is one commit per refusal group:

| Commit | What | Refusals gone | Inputs unlocked | Outputs moved (in-repo / corpus) | Ledger |
| --- | --- | --- | --- | --- | --- |
| 9012184ab | `--coverage --why` lists every task's fallbacks (harness only) | | | 0 | 0 |
| 067da7467 | step 13: `import`/`export` outside the module top is a compile error | `module declaration outside the module top` | 3 probes | 207 / 0 | 0 |
| a4615b403 | step 14: the unreachable `optional member ref` refusal deleted (see Decisions) | `optional member ref` | 0 | 0 / 0 | 0 |
| c578ea91e | step 12: of several `<option>`/`<select>` values, SSR reads the last | `option with several values` | 1 probe | 69 / 0 (SSR only vs legacy: 15) | 0 |
| 8a61d663f | objects: an object attribute with JSX, a method or an accessor is not split; handler objects are not folded | `object method attribute`, `JSX in an object attribute`, `folded object handler` | 4 probes | 158 + 73 new / 0 | 0 |
| 78e735b91 | merge of batch 3 (S3.1) | | | 0 beyond the above | |
| a2911df29 | step 19: dynamic mode's DOM half compiles as `generate: "dom"` | `dynamic option` | every input of `jsx/dynamic/dev` | 1,824 / 5,475 | 0 |
| aeaf5b123 | the unknown-`generate` and file-extension errors are the rebuild's | `generate mode`, `file extension` | every input of `jsx/unsupported-generate`, 79 of `jsx/dom/syntax-jsx` | 78 / 0 | 0 |
| 45b963682 | static values follow scoping where legacy's walk saw otherwise | `binding the transform may not see` | 3 probes | 203 / 0 | 0 |
| dd024083f | an `&&` whose left holds JSX is not memoized | `JSX in a copied expression` | 3 probes | 190 / 0 | 0 |
| 7672da4d1 | a ref target holding JSX is read once and applied when callable | `JSX in a ref` | 1 probe | 69 / 0 | 0 |
| e162915ed | `a=<b />` compiles as `a={<b />}` | `JSX attribute value` | 1 probe | 55 / 0 | 0 |
| 0a95af174 | a bare or boolean textarea default value is empty content | `textarea value`, `SSR textarea boolean value` | 1 probe | 69 / 0 | 0 |
| ddcbeae20 | an SSR `children` object is written as it is | `SSR children object` | 1 probe | 69 / 0 | 0 |
| 97e93db37 | `<Show>` callbacks: kept as the component where lowering would read differently; a static `when` lowers | the five `Show callback …` reasons | 5 probes | 193 / 0 | 0 |

"Outputs moved" counts (task, input) outcomes whose hash changed between the snapshots before
and after the commit. Probe header comments were rewritten to describe the new behavior, with
their line counts kept. Those edits also move the probe in the tasks that print the module as
written (lazy, refresh, source names, `require-import-source`), so a probe that moves "in every
task" moves 69 outcomes, not 54. Against legacy, the code differences are only the ones each
commit names.

Every commit adds no compatibility layer and deletes the code that reproduced or guarded the
quirk. Three commits remove whole mechanisms: the static-values fact's deferred-list and
hazard bookkeeping (176 lines), the DOM precheck and `Prechecked`'s textarea field, and the
plan's `<Show>` callback checks (`inert_when`, `evaluable_identifiers`, `declares`).

## How it was measured

Each commit was measured with `solid-diff --against`. The first four commits were measured
against S2: the committed `crates/solid_diff/snapshot.tsv`, and `corpus/.cache/snapshot.tsv`
recorded at the base, which reproduced S2 byte for byte. The merge brought in batch 3. Its
S3.1 corpus snapshot was recorded from a scratch checkout of e9939c399, with its own target
directory, deleted after. Its in-repo snapshot reproduced the committed one byte for byte.
Against S3.1 the merged branch moved exactly the same 434 in-repo outcomes it had moved against
S2, and 0 corpus outcomes. After that, each commit's own effect is the difference between the
scratch snapshots recorded (`--record <file>`) before and after it. The committed snapshots
are not re-recorded. That is the landing's job, as for batches 1 to 3.

For each commit, the moved outcomes were read input by input against legacy
(`solid-diff --legacy --dump`). Each commit also ran `cargo test --release` on the touched
crates, the `control` test, and the fuzz gate (`cargo test -p solid_fuzz`, seed 0x5eed, 2,000
iterations, property and legacy runs). The runtime proofs used Node 26.13 and jsdom 25.0.1
with the workspace's `solid-js` and `@solidjs/web` builds. "Before" is legacy's output
(`--legacy --dump`), which is what `transform` returned for a refused module. "After" is the
rebuild's.

**What the harness changes need.**

- `crates/solid_diff/tests/control.rs`. `intended_change` names each commit's moved probes,
  plus two task-level rules: `jsx/dynamic*dev` for step 19, and TSRX inputs of
  `jsx/unsupported-generate`. The coverage assertions of the removed reasons now assert that
  the probes compile. The precheck refuses no real input any more, so
  `precheck_refuses_only_what_the_builder_refuses` runs on two handwritten class D sources.
  `dom_precheck_refuses_only_what_the_emitter_refuses` is deleted with the DOM precheck.
- `crates/solid_plan/tests/build.rs`, `crates/solid_semantic/tests/bindings.rs`. The
  assertions of the removed reasons now check the clean answer.
- `crates/solid_fuzz/src/check.rs`. The legacy oracle accepts step 13's error, and skips inputs
  with an unsplit object attribute or a JSX-holding `&&` left (`intended_shape`). The
  generator writes both often, so `KNOWN` entries would not do.
- `crates/solid_fuzz/tests/short.rs`, `KNOWN_LEGACY`. It was re-derived three times (new probes
  re-index the mutations). It is now 1999 (step 5), 340 (step 8), 840, 1152, 1218, 1338, 1392
  (step 9), 706 (step 16), and batch 3's 1184, 1320, 1372, 1626, 1704. Each new entry is shrunk
  into `findings/`. 539, 857, 1831 (from this branch), 43, 329 (batch 3), and 700, 1366, 1997
  no longer differ at this seed, and their files are deleted. `KNOWN` stays empty.
- `__tests__/pipeline-routing.test.js`. `dynamic-dev` is the rebuild's output and differs from
  legacy's on purpose. The stats line is `9 rebuilt, 0 legacy fallback`.
- New probes: `dom-attrs-object-getter.tsx`. Extended: `ssr-option-several-values.tsx` (a
  selected `<select>`), `dom-nested-ref-assignable.tsx` (element, component and JSX-itself
  refs). `dom-components-refs.tsx` is unchanged.

## Step 13: `import`/`export` outside the module top is a compile error

**What changed.** The plan's precheck raises `solid/module-declaration-position`, "import and
export declarations are only allowed at the top level of a module", for an import or export in
a block, a function body, or a label's or branch's body. It uses batch 3's `Rejected::Error`
mechanism, and the first error wins over any refusal. The builder's own check is gone.

**Public surface.** New diagnostic code `solid/module-declaration-position`
(`solid_plan::MODULE_DECLARATION_POSITION`). The host reports only the message, as for every
other compile error.

**Outputs moved.** The three probes in every transform task (162), plus their header comments
in the passes that print the module as written (45). Corpus 0.

**Risk.** Low. It is not JavaScript, and only fuzzing writes it.

## Step 14: the unreachable `optional member ref` refusal

**What changed.** The refusal is deleted, and no output moves. oxc keeps `a?.b` in a
`ChainExpression`, so the member expressions the ref planner sees are never optional, and the
refusal could not fire. The optional-chain arms of both emitters' assignment fallbacks stay:
they are reached through the chain arm.

**Not done here: the approved compile error.** See Decisions. The user chose option (b), which
landed as follow-up A (below).

## Step 12: several `<option>`/`<select>` values

**What changed.** SSR selection reads the last `value` (or `selected`) of an `<option>`, and
the last `value` of a `<select>`. That is what the SSR markup keeps, and the output equals the
output for the element with the earlier duplicates removed. The `<select>` half is the related
case: it took the first value while its markup showed the last.

**Example diff** (`ssr-option-several-values.tsx`, `jsx/ssr`):

```diff
-var _s$2 = _$ssrSelect(v);
+var _s$2 = _$ssrSelect("z");
```

**Runtime proof.** `renderToString`, `<select value={v} value="z"><option value="z" /></select>`
with `v = "1"`. Before: `<select value="z"><option value="z"></option></select>`, with no
option selected although the markup says `z`. After: `<option value="z" selected>`.

**Finding.** The DOM writes a dynamic duplicate after the template's static one, so in the DOM
the dynamic attribute wins whatever the order. DOM and SSR disagree on duplicate attributes in
general. That is not new and not in this batch.

## Objects: not split when they hold JSX, a method or an accessor; handler objects not folded

**What changed.** `object_value` answers `None` for an object that is not splittable (JSX, a
method or an accessor, in it or in a nested object). Such an object is a value like any other,
written as it is (`_$style(_el$, _v$, _$p)`, `_$ssrStyle(…)`). A ref or event handler's object
is never folded in place.

**Runtime proof.** `dom-attrs-object-getter.tsx`, `style={{ get color() { return c(); } }}`.
Before: DOM `style.color` is empty and SSR writes `style=""`. After: `red` in both. The getter
is read in the effect's apply phase, as with any `style={obj}`. The method probe: legacy set
`color` to the function (DOM) or dropped it (SSR). It is now stringified, as any `style={obj}`
with a method is. The handler fold: `n: W + 1` instead of `n: 2`, the same value.

**Outputs moved.** `dom-attrs-object-method.tsx` and `dom-attrs-object-handler-fold.tsx`.
`dom-attrs-object-jsx.tsx` and `ssr-hydratable-spread-markup-this.tsx` compile to legacy's own
output. The new getter probe adds 73.

## Step 19: dynamic mode's DOM half compiles as `generate: "dom"`

**What changed.** The host passes the DOM's source-name options (`binding_names`,
`component_names`, `location_base`) and its dev checks to the dynamic DOM half, and the
`dynamic option` refusal goes.

**Outputs moved.** Only `jsx/dynamic/dev`, which was refused for every input, and
`jsx/dynamic-hydratable-dev` (names and `loc`): 1,824 in-repo outcomes and 5,475 corpus
outcomes. The ledger runs `jsx/dynamic` without dev, so 0 cells move.

**Runtime proof.** Dynamic dev, `<input value={v()} title={t()} />`: the user types, then `t`
changes. Before: no warning. After: `[UNCOMMITTED_INPUT_OVERWRITTEN]`, as in `generate: "dom"`
dev.

## The unknown-`generate` and file-extension errors

**What changed.** `solid_compile::transform_unknown_generate` reports, in order: legacy's
extension or parse error, the module as written when `requireImportSource` skips it, and
otherwise "The @solidjs/compiler backend implements DOM, SSR, universal, and dynamic modes
only" (`solid/configuration`). An extension oxc rejects is a configuration error with oxc's
own wording, which is legacy's message.

**Outputs moved.** 78 TSRX inputs of `jsx/unsupported-generate`. Legacy parsed their TSRX as
TSX and reported that parse error. Now they get the mode's error. `jsx/dom/syntax-jsx`: 0 moved.

## Static values: scoping and source order

**What changed.** The three shapes the static-values fact answered `Unknown` for:

- A namespace `var` stays in the namespace. Legacy let it escape and folded it into a
  module-level template. The rebuild now reads `escapes`, which is unbound at module level: a
  ReferenceError at runtime, which tsc reports too.
- A declarator before a later JSX declarator is learned like any other. The template now folds
  `x`.
- A nested root whose name source order has not bound yet reads the `const` it resolves to
  through scoping, when that is the name's one never-reassigned declaration with a static
  initializer. It is folded, as Babel's `evaluate` does.

**Why the third rule.** A plain source-order answer made `dom-nested-late-binding.tsx` throw
`ReferenceError: Cannot access 'late' before initialization` (jsdom), so I did not take it.
With the rule, the probe renders `<div><span>x</span></div>` in DOM and SSR, as legacy did.
Universal output folds too: legacy's universal output read `late` in its temporal dead zone.

**Risk.** Medium-low. This is not step 23: the global rule (source order, no module-constant
fallback) stays open. The only rule added is the nested-root fallback above.

## `&&` with JSX in its left

**What changed.** `l && r` becomes `_c$() ? r : l`, which reads `l` again. When `l` is not a
boolean expression and holds JSX, the `&&` stays as written. The order.rs copy check stays as
an invariant for any other copy.

**Runtime proof.** `store.f(<i />) && <b>{store.x}</b>`: before, `f` was called twice (DOM and
SSR). After, once. Same render.

## A ref target holding JSX

**What changed.** An assignable target holding JSX (`ref={store.refs[<u /> ? 0 : 1]}`) is
planned as the unassignable forms are: read once, and applied when it is callable.

**Behavior change (review point).** Legacy assigned the element to the member, which built the
JSX twice. The rebuild does not assign. jsdom: `refs` before `["<div></div>", null]`, after
`[null, null]`. See Decisions. Superseded by follow-up B (below): the assignment is kept.

## `a=<b />`

**What changed.** The JSX transform rewrites a JSX element or fragment written as an attribute
value into the container it means, once, before the precheck
(`solid_syntax::normalize_jsx_attribute_values`). A byte scan for `=` then `<` skips the walk in
modules that do not have one. The plan and emitters never see the bare form, and the builder
keeps an invariant refusal (`JSX attribute value not normalized`).

**Outputs moved.** `dom-show-jsx-fallback.tsx`: legacy raised "Component JSX attribute values
are not implemented yet". It now compiles as `fallback={<i>none</i>}`.

**Cost.** The byte scan runs on every module, after the parse. This was not measured with
CodSpeed.

## Textarea, SSR `children` object

A bare or boolean textarea default value is a boolean child, which renders nothing, so the
textarea is empty. Legacy inserted it as a hole. The render is `<textarea></textarea>` before
and after (DOM and SSR). The DOM precheck existed only for this refusal, and it is deleted.

An SSR `children={{ … }}` object is written as it is. Legacy folded its values in place, which
gives the same value.

## `<Show>` callbacks

**What changed.** The semantic Show facts keep the component, with no lowering, when the
lowered ternary would change what the callback reads:

- a bare read of the parameter anywhere but as a component prop's whole value;
- a `u()` whose shape decides something, unless `when` is a getter call;
- a static marker before `when` or the body. The ternary tracked what the marker keeps static.
  The component's prop is now the plain value (`when: /*@static*/ user()`).

Lane 3 noted that lifting the shape check in the plan made the DOM emitter panic. Deciding
before the plan does not, because the emitters never see a lowered `<Show>` they cannot write.
A static `when` was refused only because of where legacy evaluates the copies of `when`. It
now lowers like any other, and on its probe the output is legacy's own.

**Runtime proof.** All three kept-component probes render as before in DOM and SSR (for
example `<p><b>1</b></p>` for the shape probe).

## Decisions for the reviewer

1. **Step 14's compile error was not implemented.** The approval rested on the doc's "legacy
   has no assignment for it and fails". That is wrong. The Babel plugin compiles
   `<Comp ref={binding?.prop} />` to `!!binding && (binding.prop = r$)`, and silently drops
   `binding?.[prop]` and `binding.nested?.prop` (dom fixtures `components` template35-37,
   `attributeExpressions` line 387). Making every optional-member ref a compile error turns 9
   Babel fixture files into errors (486 outcomes). The implementation exists as a patch in my
   scratch directory (`step14-error-variant.patch`, with a probe). Options: (a) the error for
   every optional member (as approved); (b) the error only for the forms Babel drops silently,
   keeping `ident?.prop`'s guarded assignment; (c) nothing (this branch).
2. **A ref target holding JSX loses its assignment fallback** (commit 7672da4d1). The
   alternative keeps the assignment by hoisting the key into a temp (an emitter change), or
   makes it a compile error with a new code.
3. **Step 22 (DROPPED by the user)** is untouched: server-side refs are still evaluated.

The user decided (b) for 1 and the temp for 2. Both landed after the batch, as follow-ups A and
B.

## Landing

On `rebuild-19-simplify4-landed`, from `rebuild-18-simplify3-landed` (S3.1), with this branch
and batch 5's step C0 (`solid-diff --canonical`, harness only) merged in (63d48c84a, 200ba99b8).
The merged tree records byte for byte what this branch's head records, so C0 moves nothing.
Against S3.1: 3,179 in-repo outcomes moved and 73 are new, and 5,475 corpus outcomes moved.
The snapshots were recorded at each commit in a scratch checkout, and every commit's count is
the table's, with two exceptions. The objects row's "158 + 73 new" is 85 + 73, because 158
already counts the new probe. Step 19 moves 1,904 in-repo outcomes, not 1,824. All of them are in
`jsx/dynamic/dev` (971) and `jsx/dynamic-hydratable-dev` (933), and its corpus count is exact.
The snapshot is S4 (1e0a889cf). The ledger run moves 0 cells.

### Follow-up A: optional component refs Babel drops are a compile error (5ba25a718, S4.1)

`ref={a?.b}` on a component keeps Babel's `!!a && (a.b = r$)`. Every other optional chain as a
component ref has no assignment, and Babel drops the prop without a word: `a?.[k]`, `a.b?.c`,
`a?.b.c`, `a?.()` and deeper chains, through `!`, `as` and `satisfies`. It is now a compile
error in every mode, raised by the precheck: "A component ref cannot be an optional chain other
than `object?.property`: nothing can be assigned to it". A native element applies any optional
chain when it is callable, as Babel does, and does not change.

The related case is `a?.b!`. oxc keeps the `!` inside the chain, so legacy dropped the prop,
while Babel kept the guarded assignment. It now keeps the assignment
(`solid_plan::guarded_ref_member`).

**Public surface.** New diagnostic code `solid/ref-optional-target`
(`solid_plan::REF_OPTIONAL_TARGET`).

**Outputs moved** (vs S4): 365 new outcomes on 5 probes. These are
`dom-error-ref-optional-{computed,nested,deep,call}.tsx` and `dom-ref-optional-kept.tsx`.
`dom-components-refs.tsx` moved 69: its `o` (`holder?.a.b`) moved into the deep probe, and its
line is now a comment. Two existing inputs write rejected forms: Babel's
`__dom_fixtures__/components` (template36, template37) and `__universal_fixtures__/components`
(template29, template30). Each now fails with the error in 55 tasks, every `jsx/` and `vite/`
task except `jsx/unsupported-generate` and `jsx/dom/require-import-source`. The corpus writes
no rejected form: 0 moved, ledger 0.

The vitest suites that compile those fixtures (parity, cross-mode parity, option matrix, the
DOM/universal/dynamic-universal fixture reuse) leave their rejected lines out, through
`withoutRejectedRefs` in `parity/harness.js`, next to `namespaceElements`' parser carve-out.
Babel compiled those lines to `createComponent(Comp, {})`, so no parity expectation changes.
Each of the three Oxc outputs loses those two lines. `KNOWN_LEGACY` is re-derived (the probes
re-index the mutations): 923 (step 5) replaces 1999, and 637 (the `<Show>` callback kept as the
component) comes in. Both are shrunk into `findings/`, and the legacy check treats the new error
as it treats step 13's.

### Follow-up B: a ref target holding JSX keeps its assignment (6830602ff, S4.2)

An assignable ref target holding JSX (`ref={store.refs[<u /> ? 0 : 1]}`) is
`RefKind::AssignableOnce` / `ComponentRef::AssignableOnce`. Its object, and its key when it is
computed, go into temps in source order. The member of the temps is read, and the element is
assigned to it when the value is not callable:

```js
var _ro$ = store.refs;
var _rk$ = _tmpl$2() ? 0 : 1;
var _ref$ = _ro$[_rk$];
typeof _ref$ === "function" || Array.isArray(_ref$) ? _$ref(() => _ref$, _el$) : _ro$[_rk$] = _el$;
```

A component ref writes the same statements in its `ref(r$)` method (`solid_props::target_temps`
for both emitters).

**Runtime proof** (Node 26.13, jsdom 25.0.1): `dom-nested-ref-assignable.tsx`'s `<div>` (`a`)
and a component that applies its ref to a `<p>` (`c`), with a store that logs its `refs` writes:

| | `refs` writes | `<u>` built |
| --- | --- | --- |
| legacy | `refs[0] = <div>`, `refs[0] = <p>` | 4 times (each target read twice) |
| batch 4 | none (`[null, null]`) | 2 times |
| now | `refs[0] = <div>`, `refs[0] = <p>` | 2 times (once per target) |

In SSR, `c`'s ref is assigned to `refs[0]`, as legacy did and batch 4 did not.

**Outputs moved** (vs S4.1): `dom-nested-ref-assignable.tsx` only (69, with its header comment
rewritten and its line count kept). Corpus 0.

### Fix: a bound `<select>` leaves out every `value` attribute (3a71f764e, S4.3)

The landing's long fuzz run (seed 0xb4, 100,000 iterations, property mode, every task) found 3
panics, "every runtime value was taken from the root", on any `<select>` with two `value`
attributes in SSR. They come from step 12, and this branch's head panics the same way. The plan
left the first `value` slot out of a bound select's markup, while the selection read the last.
The last one's expression was then taken twice. A bound select now leaves out every `value`
slot and reads the last. That is "the output for the element with the earlier duplicates
removed", as step 12 says. `ssr-option-several-values.tsx`'s `q` moves with it: its markup wrote
the last value (`<select value="z">`), which a lone `value="z"` does not.

**Outputs moved** (vs S4.2): `ssr-option-several-values.tsx` in its 11 SSR tasks, and 73 new on
`ssr-select-several-values-runtime.tsx`. Corpus 0. The same run then has 0 findings.
`KNOWN_LEGACY`, re-derived again: 781 (step 5); 397, 706, 1315, 1319, 1751, 1857 (step 16);
340 (step 8); 840, 1152, 1218, 1338, 1392 (step 9); 187 (batch 3 step 2); 607, 1184, 1320,
1372, 1626, 1704 (batch 3 step 3); 1819 (textarea). `KNOWN` is empty.

## Not in this batch

- **Class D, cleared by batch 5** (batch 5 deletes `solid_plan::traverse`/`order.rs` and both
  `shape.rs`, so these are not taught to the replay): `JSX in a class inside a root`
  (`dom-nested-class.tsx`), `function in a computed method key` (`dom-this-computed-key.tsx`),
  `a root whose value is a root as written` (`dom-show-body-root.tsx`,
  `ssr-root-value-root.tsx`), `JSX dropped from the output` (`dom-nested-class-fields.tsx`,
  `universal-this-tags.tsx`, SSR only).
- **`fragment inside a condition branch`** (`universal-conditions-deep-object.tsx`, universal
  and dynamic). The universal shape does not describe a fragment under an object in a
  condition branch. Clearing it means adding a nested-root shape to `universal::shape`, which
  batch 5 deletes, so it waits for batch 5.
- TSRX: no refusal is left outside batch 3's scope (`--coverage` shows none on the TSRX
  probes).
- Open steps that clear no reached refusal: 11, 15, 17, 20, 21, 23 (the global rule), 24, 25,
  and 26 (batch 5).

## Coverage at the end

`solid-diff --coverage --why` on 97e93db37 lists fallbacks under exactly these reasons, all of
them in the two groups above: `function in a computed method key` 53, `JSX in a class inside a
root` 53, `a root whose value is a root as written` 51, `JSX dropped from the output` 20,
`fragment inside a condition branch` 16. Every one is a probe: 7 inputs in all. No corpus
input, fixture, example or `packages/web/test` file falls back in any task. At the base, 25
reasons fell back, including `generate mode` and `dynamic option` on every input of their
tasks.

## Can legacy be deleted now?

**No, not yet.** What remains:

1. **The seven probe inputs above.** Class D goes with batch 5. `fragment inside a condition
   branch` goes with batch 5's universal layout, or gets a refusal turned into a compile
   error. Until then the host needs a fallback for them.
2. **Refusal reasons no input reaches**, which would become internal errors once legacy is
   gone. Each needs a decision (port it, or make it a compile error with a code):
   - `lone surrogate`, `empty spread prop`, `empty component prop`,
     `dynamic class combination`, `foreign child`, `SSR foreign element`,
     `SSR boolean child property`, `SSR hydratable textContent`,
     `SSR function hole in a select`, `SSR folded select value`,
     `SSR object key without text`, `SSR one child without a memo` (step 15),
     `built-in the transform may see as shadowed` (step 11), `static marker on a Show`,
     `Show JSX fallback attribute`, `Show in an unexpected position`, and the `fragment`/
     condition reasons of class E.
   - The invariants: `output shape mismatch`, `unplanned root`, `unclassified expression`,
     `this capture left unplaced`, `DOM marker never declared`,
     `JSX attribute value not normalized`, the order.rs copy check, and the remaining
     `textarea value` / `SSR textarea boolean value` / `binding the transform may not see`
     arms, which no input reaches.
3. The host plumbing of `legacy-removal.md` steps 6 and 7 is unchanged. That is routing,
   `src/legacy.rs`, `src/stats.rs`, the refusal API, and the Rust API module. The
   unknown-`generate` error no longer needs legacy (this batch).

With batch 5 and decisions on item 2, step 3's gate (`--coverage`: 0 fallbacks on every task)
can be met, and steps 6 and 7 can start.

## Full suites

On the batch head, with `CARGO_BUILD_JOBS=6`:

| Suite | Result |
| --- | --- |
| `cargo test --workspace` | 171 passed, 0 failed |
| `--exclude solid_diff --no-default-features` | 136 passed, 0 failed |
| `--exclude solid_diff --no-default-features --features tsrx` | 180 passed, 0 failed |
| `cargo clippy --workspace -- -D warnings` | clean (after 17a84800f) |
| vitest, native release build | 7,560 passed, 3 skipped, 0 failed. The ledger (`corpus.test.js`) does not move: 0 cells. `option-matrix` skips dynamic + `dev:true` (step 19 diverges from Babel on purpose, fd8be31e0) |
| `cargo test -p solid_fuzz` (seed 0x5eed) | passes. `KNOWN` is empty, `KNOWN_LEGACY` as listed above |
| `solid-diff --facts` | facts: 0 disagreed, 0 unanswered. Static values: 35 disagreed, all on the three binding probes (intended). Hoisted props: batch 2's 4 disagreed (step 10), and 4 unanswered on `dom-show-jsx-fallback.tsx` and `dom-show-callback-marked-body.tsx`, which legacy errors on or the rebuild refused before |

Not run: CodSpeed. The JSX attribute normalization adds a byte scan per module, and the Show
facts read static markers. Both are linear and cheap, but they were not measured against `main`
(`no-perf-regression`).
