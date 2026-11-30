# Simplification: legacy's quirks, one output change at a time

The rebuild matches legacy byte for byte, so it reproduces legacy's quirks on purpose. Each
reproduction lives in a named place (`DESIGN.md:943-951`, migration step 7). This is the
inventory of those quirks. For each one it gives where it lives, what legacy does, what the clean
behavior is, the output change that follows, and the risk. Quirks that are refused today, not
reproduced, are included too: the clean behavior is also what clears the refusal
(`cutover.md` §6).

**How each step lands.** One quirk per commit, as `DESIGN.md:22-32` item 2 requires. The commit
records its effect with `solid-diff --record` (on the rebuild, against the snapshot:
`legacy-removal.md` §4.1) and `node scripts/corpus.mjs run --update`. The review reads the moved
outcomes and the ledger diff, which must show only the change the step names. The commit also
deletes the code that reproduced the quirk. Every step needs `legacy-removal.md` steps 1-2 first:
once the rebuild differs from legacy on purpose, a comparison against legacy fails.

**Order.** Cheapest and safest first. A step is cheap when it deletes a refusal or a special case
and moves few outcomes. It is safe when the new output is plainly correct (often a ReferenceError
fixed) and stays out of hydration, where client and server must agree. Steps 27 and 28 move no
output; they are placed where their dependencies allow.

**Line numbers.** The same convention as `cutover.md`. Files in `solid_plan`, `solid_emit_dom` and
`solid_emit_ssr` (except `hoist.rs`) are cited at lane 3 (cf9ffd42c), everything else at
c54037103.

**The corpus ledger has no TSRX.** It holds no `.tsrx` file (`corpus/lib.js:21`) and has 7 JSX
tasks without source maps or option variants (`corpus/lib.js:55-67`). A TSRX, source-map or
option-variant change therefore moves only the solid-diff snapshot (84 tasks) and the fixture
suites, and the step says so.

## Summary

| # | Quirk | Risk | Clears refusal | Status |
| --- | --- | --- | --- | --- |
| 1 | TSRX without a source map: every span zeroed (issue 10) | low | `TSRX without a source map` | done, batch 1 (fc8d6cbaa) |
| 2 | TSRX built-in shadowing keyed by span start (issue 09) | low | `TSRX built-in shadowed at offset 0` | done, batch 1 (da0915faa) |
| 3 | SSR hoisted props keyed by span start | low | `SSR hoisted props of components sharing a span start` | done, batch 2 (682aff229): no output moved |
| 4 | Fragment array spans (maps only) | very low | | done, batch 2 (032de84e5) |
| 5 | The last error recorded wins | low | | done, batch 1 (f642c5595): first error only |
| 6 | `this` in a fragment class arrow (issue 07) | low | `this in a fragment class arrow` | done, batch 1 (3661e3c26) |
| 7 | Captures legacy places late, or reads as bindings | low | 3 `this` reasons | done, batch 2 (636ef1c34): guarded refs |
| 8 | A claimed DOM marker handed to the next node | low | `DOM marker never declared` | done, batch 2 (e9eea3e47) |
| 9 | A nested SSR ref dropped | low | `SSR nested ref dropped` | done, batch 2 (87c01e66e) |
| 10 | `hoistProps` reading the module's `Array`/`undefined` | low | 2 hoisting reasons | done, batch 2 (f6a25cc32) |
| 11 | Built-in shadowing: type-only imports, enums, namespaces | low | `built-in the transform may see as shadowed` | done, batch 6 (6817012ce): scoping's answer, `Shadowing::Unknown` gone |
| 12 | `<option>` with several values | low | `option with several values` | done, batch 4 (c578ea91e): the last wins, `<select>` too |
| 13 | Module declarations outside the module top | low | `module declaration outside the module top` | done, batch 4 (067da7467): `solid/module-declaration-position` |
| 14 | Optional member refs | low | `optional member ref` | done, batch 4: refusal deleted (a4615b403, unreachable); follow-up A (5ba25a718): `solid/ref-optional-target` for the component refs Babel drops, `ident?.prop` keeps its guarded assignment |
| 15 | SSR one dynamic child without a memo helper | low | `SSR one child without a memo` | done, batch 6 (3105ab5b2): the getter returns the child as written |
| 16 | SSR statement temps taken by a later function (issue 08) | medium-low | 2 SSR setup reasons | done, batch 1 (ce3b8bf44) |
| 17 | Universal names a `_ref$` for a ref it drops | low | | open |
| 18 | `_$name2` for the universal renderer's helpers in dynamic mode | low | | done, batch 1 (6b54c62f7): fixed name rule |
| 19 | Dynamic mode's DOM half: no dev checks, no source names | low | `dynamic option` | done, batch 4 (a2911df29) |
| 20 | Refresh: labels taken as names, a generated first statement as a render call | low | | open |
| 21 | SSR turns every class arrow expression body into a block | medium-low | | open |
| 22 | SSR `_ref$` temps nothing reads | medium | | dropped by the user: server refs keep being evaluated |
| 23 | Static values by walk timing and mode | medium | `binding the transform may not see` | refusal cleared, batch 4 (45b963682): scoping answers the three unmodeled shapes; the global rule stays open |
| 24 | Refresh signatures hashed from a Babel-compatible printer | medium | | open |
| 25 | Babel's `filterChildren` count of whitespace text | high (hydration) | | open |
| 26 | Numbering and template order in legacy's lowering order, and `shape.rs` mirroring `build.rs` | high (volume) | class D (`cutover.md` §6.4) | open: batch 5; 4 class D reasons (6 probes) and `fragment inside a condition branch` are the only refusals left (batch 6, Coverage at the end) |
| 27 | SSR props-builder duplication | perf only | | done, batch 3 (7618e44a6): the leaf builders, in `solid_props`; the layout walks stay per emitter |
| 28 | TSRX scanned, projected and parsed twice | low (error text) | | blocked: needs an API in the pinned `tsrx-org/oxc` engine (batch 3) |

28 quirks. Batch 1 (`simplification-batch-1.md`) landed six of them, batch 2
(`simplification-batch-2.md`) six more, batch 3 (`simplification-batch-3.md`) one, with three
defects that are not on this list (dashed `prop:` names, member tags that are not values with
the printer's operand parentheses, and DOM child order after a value folded through a binding).
Batch 4 (`simplification-batch-4.md`) landed steps 12, 13 and 19, deleted step 14's
unreachable refusal, and cleared the refusals of `cutover.md` §6 outside class D: options,
objects, `&&` copies, JSX in refs and attribute values, textareas, the SSR `children` object
and the `<Show>` callbacks. Batch 6 (`simplification-batch-6.md`) landed steps 11 and 15, made a
value that folds to the empty string no child (batch 3's follow-up), and cleared every refusal
reason no input reached: each compiles, or is a compile error (broken invariants are the new
`solid/internal`). Only batch 5's reasons are left. Its two follow-ups (the user's decisions) made the component refs
Babel drops a compile error, and kept the assignment of a ref target holding JSX.

## Steps

### 1. TSRX without a source map: every span zeroed (issue 10)

- **Where.** The refusal is at `crates/solid_compile/src/lib.rs:376-390`, made before the
  frontend runs (the cutover removed the frontend check that ran first). Legacy's clearing is
  `solid_tsrx::spans::clear_generated_spans(program, false)`, which runs `AllSpanClearer`
  (`crates/solid_tsrx/src/spans.rs:15-31`; called at `solid_legacy/src/compiler.rs:363-366`).
- **Legacy.** Without `sourceMap`, it sets every span of the lowered TSRX tree to 0.
  `/*@static*/` markers are then ignored, so a hole marked static stays reactive. Comments are
  dropped, including `webpackChunkName` and `@vite-ignore`. Dev `loc` and transform error
  positions become `1:1`.
- **Clean.** Clear only the empty, generated spans in both modes, which is what the source-map
  branch already does and what the rebuild's tree always has (`crates/solid_syntax/src/tsrx.rs:56`).
  Delete the refusal and `AllSpanClearer`.
- **Output change.** TSRX `transform` without `sourceMap` gives the same code as with it, minus
  the map. It moves the solid-diff snapshot's TSRX inputs in the non-map JSX tasks: 77 TSRX
  inputs, minus the 19 frontend errors, which do not move. It moves no corpus ledger cell, and it
  may move TSRX expectations in the vitest fixture suites without a source map. Look at
  `__tests__/tsrx-source-comments.test.js` first. The decision is already recorded
  (`DESIGN.md:928-934`, step 6: "its comment placement changes as an intended ledger change").
- **Risk.** Low. `@solidjs/vite-plugin` always passes `sourceMap: true`, so Vite builds already
  get the clean output. The change makes direct callers match it.

### 2. TSRX built-in shadowing keyed by span start (issue 09)

- **Where.** `shares_shadowed_start` (`crates/solid_syntax/src/tsrx.rs:69-114`) and its refusal
  (`crates/solid_compile/src/lib.rs:393-398`). Legacy's scan records `span.start` for each shadowed
  tag (`shared/bindings.rs` `ShadowScanner::check_tag`, per the issue).
- **Legacy.** Generated `For`/`Show`/`Switch` tags all start at offset 0. One local binding of
  that name in one function makes every generated tag in the file look shadowed. They are written
  bare and never imported, which throws a ReferenceError.
- **Clean.** The rebuild already decides shadowing per tag reference by `NodeId` from scoping
  (`crates/solid_semantic/src/shadowing.rs:27-36, 72-101`). Delete the prefilter and the refusal.
- **Output change.** TSRX modules where one function binds a built-in's name. The other
  functions' generated tags become `_$For`/`_$Switch`/`_$Match` with imports. In the snapshot:
  the two shadowing probes (`tsrx-*` in `crates/solid_diff/probes`). The ledger does not move.
- **Risk.** Low.

### 3. SSR hoisted props keyed by span start

- **Where.** `crates/solid_passes/src/jsx/ssr.rs:143-150`, and the start bookkeeping in
  `hoist::Registry` (`shares_a_start`, `crates/solid_emit_ssr/src/hoist.rs`).
- **Legacy.** `hoistProps` finds a component's props objects by span start. Generated TSRX
  components (a `Dynamic` from a dynamic tag, S4) share offset 0, so legacy mixes their temps and
  captures.
- **Clean.** Key props sites by the node the registry already records. Delete the refusal and
  `shares_a_start`.
- **Output change.** The 13 TSRX inputs refused in the two SSR `hoistProps` source-map tasks (S6
  commit message) compile with each component's own captures. The ledger does not move.
- **Risk.** Low. It is limited to TSRX SSR with `hoistProps`, and the hoisting walk itself does
  not change.

### 4. Fragment array spans (maps only)

- **Where.** `crates/solid_emit_dom/src/component.rs:132-139`, where `array_span` is the
  fragment's span in universal output and the plan's `array_span` otherwise. The plan sets that
  to the first child's span (`crates/solid_plan/src/component.rs:441`) or to the `<Show>`'s
  (`show.rs:469`).
- **Legacy.** The DOM transform spans a fragment's array like its first child, and the universal
  transform like the fragment.
- **Clean.** Span it like the fragment, in every mode. Delete `Fragment::array_span`
  (`crates/solid_plan/src/lib.rs:846`) and `FragmentLayout::array_span`.
- **Output change.** Source maps only: the `map` field in the `*/source-map` tasks, and the
  `/<hash>` half of the `vite/*` ledger cells, for modules with a fragment of several children.
  No code changes.
- **Risk.** Very low.

### 5. The last error recorded wins

- **Where.** `State::lower_after_error` (`crates/solid_plan/src/order.rs:773-800`) and its callers
  (`:1270-1300` for declarations, `:1448-1462` for class properties); `RootLowering::recorded`
  (`crates/solid_emit_dom/src/lib.rs:765, 788-795`); the inline walk's recording
  (`crates/solid_emit_dom/src/universal.rs:836-866`).
- **Legacy.** Some transforms record an error and keep lowering: the universal transform after a
  root lowered inline fails; the DOM and universal transforms after a root in a declaration fails
  (bare, under a TypeScript wrapper, or inside an initializer); the DOM transform after a class
  property root fails. The last error recorded is the one reported (`DESIGN.md:830-835`).
- **Clean.** The first error in lowering order stops the walk, as everywhere else. Better still,
  report every error as a `Diagnostic` and fail with the first.
- **Output change.** Only the message of modules with two or more compile errors in one
  declaration, class or inline root: their `E:<hash>` cells and the snapshot's `error` field.
  Probes `dom-error-*.tsx` (lane 3 added `dom-error-wrapped-declarator.tsx` and
  `dom-error-call-declarator.tsx`).
- **Risk.** Low. Error text only, and the code it deletes was found by fuzzing because it is
  easy to get wrong.

### 6. `this` in a fragment class arrow (issue 07)

- **Where.** `crates/solid_plan/src/build.rs:346-354` (refusal) and `Builder::class_arrow_fragments`.
- **Legacy.** In the DOM transform's `lower_class_field_value`, a `JSXFragment` body falls through
  the arm that takes the capture. `_self$` is read and never declared (ReferenceError), or is
  declared at the top of a later, unrelated method.
- **Clean.** Treat a fragment body like an element body: `CapturePlacement::ArrowField`, a block
  body `{ const _self$ = this; return [...]; }`. That is the Babel plugin's output in the issue.
- **Output change.** DOM class fields `= () => <>…{this.x}…</>`. The later method loses the stray
  capture. Corpus: expected 0 cells. Snapshot: the probes that hit the refusal.
- **Risk.** Low. It fixes a crash.

### 7. Captures legacy places late, or reads as bindings

- **Where.** `this captured in a generated function` (`crates/solid_plan/src/order.rs:813-822`),
  `this captured at the end of a class method list` (`:1228-1236`), and `this as a ref or handler`
  (`crates/solid_plan/src/build.rs:1533-1546`, `component.rs:248-250`).
- **Legacy.** Legacy places a capture at the top of whatever function closes next, even a
  generated one. It places a class method's capture only after a statement, so a capture made by
  the last method is not placed in it. Its pre-pass writes `_self$` for a bare `this` and then
  reads `_self$` as a binding: an assignable ref target, or a handler identifier.
- **Clean.** A capture goes at the top of the source function that owns the `this`, or around the
  root when no function does (`EmitOrder::captures` already says where). A bare `this` as a ref
  or handler is the captured value: a callable ref, or a handler expression.
- **Output change.** Rare. Expected 0 corpus cells; the snapshot's capture probes.
- **Risk.** Low.

### 8. A claimed DOM marker handed to the next node

- **Where.** `crates/solid_emit_dom/src/lower.rs:198-202, 242, 492, 680-690`
  (`pending_walk`, `pending_for`).
- **Legacy.** A marker claimed for a node that never takes it is left undeclared, and its name
  goes to the next node walked, possibly in another root. Found by fuzzing.
- **Clean.** Declare each claimed marker in the root that claims it, or claim none.
- **Output change.** Rare. The fuzz-found probes.
- **Risk.** Low.

### 9. A nested SSR ref dropped

- **Where.** `crates/solid_emit_ssr/src/lib.rs:611-615`.
- **Legacy.** Where escaping leaves a nested element as it is, a template of one part is written
  as its name, `_tmpl$N`, before its temps are placed, so its ref temp is dropped.
- **Clean.** A template with temps is always `_$ssr(_tmpl$N)` with its temps placed.
- **Output change.** SSR modules with a ref on a nested element that is the whole of its
  template. Rare.
- **Risk.** Low.

### 10. `hoistProps` reading the module's `Array` and `undefined`

- **Where.** `crates/solid_passes/src/jsx/ssr.rs:55-72`.
- **Legacy.** The hoisted ref method's `Array.isArray`, and the `undefined` that a spread element's
  call or an option writes, are scanned as references. A module binding named `Array` or
  `undefined` becomes a capture.
- **Clean.** Identifiers the builder generates are never captures. The registry knows which ones
  they are (`hoist::Registry`).
- **Output change.** SSR with `hoistProps` in modules that bind `Array` or `undefined`.
  Essentially none in the corpus.
- **Risk.** Low.

### 11. Built-in shadowing: type-only imports, enums, namespaces

- **Where.** `crates/solid_semantic/src/shadowing.rs:7-12, 72-101` (`Shadowing::Unknown`) and the
  refusal at `crates/solid_plan/src/component.rs:115-121`.
- **Legacy.** Its scan registers a type-only import, so with `import type { Show }`, `<Show>` is
  written bare and the import is erased (ReferenceError). It does not register enums or
  namespaces, which are values.
- **Clean.** Scoping's answer: a value binding shadows the built-in, and a type-only binding does
  not.
- **Output change.** Modules that import a built-in's name as a type, or declare an enum or
  namespace with that name. Rare.
- **Risk.** Low.

### 12. `<option>` with several values

- **Where.** `crates/solid_plan/src/build.rs:898-905`.
- **Legacy.** Of two `value` (or `selected`) attributes, it reads one as written and the other as
  the value.
- **Clean.** The last one wins, as the attribute dedupe already decides elsewhere (`solid_html`).
- **Output change.** SSR `_$ssrOption` arguments for such options. Rare (fuzz-found).
- **Risk.** Low.

### 13. Module declarations outside the module top

- **Where.** `crates/solid_plan/src/build.rs:2343-2350`, `crates/solid_plan/src/precheck.rs:190-196`.
- **Legacy.** oxc parses an `import` or `export` inside a block, which is not JavaScript. Legacy
  reads the import's bindings as locals and walks the export's declaration as a statement.
- **Clean.** A compile error: "import and export declarations are only allowed at the top level
  of a module". This adds a diagnostic code (public surface: list it in the step's PR).
- **Output change.** `E:` cells for such inputs. Fuzz-found only.
- **Risk.** Low.

### 14. Optional member refs

- **Where.** `crates/solid_plan/src/build.rs:1826-1829`.
- **Legacy.** `ref={a?.b}` has no assignment form, and legacy fails.
- **Clean.** A compile error with a code ("a ref target cannot be an optional member"). The
  alternative, treating it as a callable, would hide the mistake.
- **Output change.** `E:` cells. Rare.
- **Risk.** Low. New diagnostic code (public surface).

### 15. SSR one dynamic child without a memo helper

- **Where.** `crates/solid_emit_ssr/src/component.rs:64-77`.
- **Legacy.** With `memoWrapper: false`, the getter of one wrapped dynamic child takes the body of
  any call whose first argument is a function. That changes what the child evaluates.
- **Clean.** The getter returns the child as written.
- **Output change.** Only the `jsx/ssr/memo-wrapper-off` snapshot task (and its universal and DOM
  siblings if they share the path). The ledger runs with the default memo helper and does not
  move.
- **Risk.** Low.

### 16. SSR statement temps taken by a later function (issue 08)

- **Where.** The plan's flags `RootSite::VarInit::{function_follows, jsx_beside, elements_beside}`
  (`crates/solid_plan/src/lib.rs:181-188`) and `Write::function_body` (`:421`); the refusals at
  `crates/solid_emit_ssr/src/lower.rs:160-189` and `crates/solid_plan/src/order.rs:924-948`
  (`stolen`).
- **Legacy.** `process_statements` shares one `pending_statements` list. A function body that
  the walk enters while the outer statement is still being visited (a later declarator's arrow,
  an object method, or a component's getter or thunk in the same statement) takes the outer
  root's `var _v$` (ReferenceError in `renderToString`).
- **Clean.** A statement root's temps are always one `var` before its statement, which is the
  Babel plugin's output in the issue.
- **Output change.** SSR statements with several declarators that mix a root with temps and a
  function body. Also the module-level `this`-capture variants (`DESIGN.md:642-651`). Expected
  few corpus cells.
- **Risk.** Medium-low. It touches SSR `var` placement, which `hoistProps` reads
  (`hoist::Registry` records where each `var` lands), so run the hoisting probes.

### 17. Universal names a `_ref$` for a ref it drops

- **Where.** `crates/solid_emit_dom/src/component.rs:26-33` (`ComponentRef::Dropped`,
  `PropEntry::is_literal_ref`).
- **Legacy.** The universal protocol allocates `_ref$N` and imports `applyRef` for a component ref
  it then drops (no assignable target, or written without an expression).
- **Clean.** No name, no import, as in the DOM.
- **Output change.** Universal and dynamic modules with such refs: later `_ref$N` numbers drop
  by one and `applyRef` leaves the imports. Ledger: the `jsx/universal` and `jsx/dynamic` cells of
  those files.
- **Risk.** Low. Names and imports only.

### 18. `_$name2` for the universal renderer's helpers in dynamic mode

- **Where.** `RENDERER_HELPERS` (`crates/solid_emit_dom/src/lib.rs:570`), `helper_import` and
  `renderer_suffix` (`:634-674`).
- **Legacy.** In dynamic mode, every helper of the universal renderer is imported with the suffix
  `2` (`_$createElement2`, `_$insert2`, …), whether or not it collides with a DOM helper.
- **Clean.** One `Imports` table keyed by (module, name), with locals from `Names::fresh`. A suffix
  appears only when both renderers import the same name (`insert`, `spread`, …).
- **Output change.** Every dynamic-mode module with a universal element: helpers only the
  universal renderer uses lose the `2`. Ledger: the `jsx/dynamic` column.
- **Risk.** Low. Local names only.

### 19. Dynamic mode's DOM half: no dev checks, no source names

- **Where.** `src/rebuilt.rs:226-252` (`binding_names: false`, `component_names: false`,
  `location_base: None`, and the `dynamic option` refusal for dev without hydration).
- **Legacy.** The dynamic transform's DOM half never names bindings or components, and in dev
  output without hydration it writes no stateful-property checks.
- **Clean.** DOM elements in dynamic mode compile as `generate: "dom"` does under the same
  options.
- **Output change.** Dynamic tasks with `dev` or `sourceNames`: `jsx/dynamic/dev` (all refused
  today) and the dev variants. The ledger's `jsx/dynamic` is not dev and does not move.
- **Risk.** Low.

### 20. Refresh: labels taken as names, a generated first statement as a render call

- **Where.** `crates/solid_passes/src/refresh.rs:90-94` (`jump_labels`) and `:218-229` (a
  `NodeId::DUMMY` statement at offset 0 counts as a render call).
- **Legacy.** Every label a `break`/`continue` names counts as a taken name. A generated statement
  spanned at 0 counts as a render call when one starts the module.
- **Clean.** Labels live in another namespace and never collide with bindings. Only source
  statements are render calls.
- **Output change.** Refresh outputs in modules whose labels spell a generated name. The second
  case only arises when another pass hands refresh a tree, which the `passes` option would do
  (Feature-cost proof below). Rare.
- **Risk.** Low.

### 21. SSR turns every class arrow expression body into a block

- **Where.** `crates/solid_passes/src/jsx/ssr.rs:6, 195, 810-830` (`visit_property_definition`).
- **Legacy.** `lower_class_field_value` makes every class property arrow's expression body a block
  `{ return value; }`, with or without JSX.
- **Clean.** Make a block only when there is something to put before the `return`: a capture or
  temps.
- **Output change.** SSR modules with class property arrows. The ledger's `jsx/ssr*` cells of
  those files.
- **Risk.** Medium-low. The split between capture and temps, and Babel's `Scope.push` placement
  (`DESIGN.md:496-503`), must stay as they are.

### 22. SSR `_ref$` temps nothing reads

- **Where.** `crates/solid_emit_ssr/src/attrs.rs:341-347` (`Init::Ref`) and `lower.rs:295-298`
  (`declare`). Listed in `DESIGN.md:951` ("unused SSR `var`s").
- **Legacy.** A native element's `ref` becomes `var _ref$ = expr;`, which the template never reads.
- **Clean.** Do not evaluate refs on the server, since they are never called there.
- **Output change.** SSR modules with refs on native elements: the temp goes, and later `_ref$N`
  numbers drop.
- **Risk.** Medium. A ref expression with a side effect, such as `ref={register("x")}`, stops
  running on the server. That is a behavior change, and the changeset must state it.

### 23. Static values by walk timing and mode

- **Where.** `crates/solid_semantic/src/bindings.rs` (the whole module: `CollectAt` at `:39-47`,
  the replay of learned and forgotten declarations at `:1-28`); the per-mode timing at
  `crates/solid_compile/src/lib.rs:428-451`; the `Visible::Unknown` refusal
  (`crates/solid_plan/src/build.rs:1833-1877`).
- **Legacy.** A binding folds into a template only once its statement has been processed: after
  the statement in DOM and universal output, before it in SSR. It is forgotten when its statement
  list ends, the last binding learned wins, and a name with no visible binding folds to the
  module's top-level `const` of that name, wherever that is declared (`DESIGN.md:311-322`).
- **Clean.** A reference folds when it resolves, through scoping, to a never-reassigned `const`
  declared before the root in source order with a static initializer. The rule is the same in
  every mode, and there is no fallback to a module constant of the same name.
- **Output change.** Templates fold more or fewer constants. `const a = "x", b = <p>{a}</p>` folds
  in the DOM, and a shadowed name no longer folds to an unrelated module constant. The last
  `--facts` run counted about 245 rewritten "constants inlined" questions and 54 reads the fact
  answers `Unknown`. Expect `jsx/*` ledger cells in every mode.
- **Risk.** Medium. Folding decides whether text is in the template or a hole, and the hydration
  markers follow from that. The DOM and SSR rules change together, to the same rule, which also
  removes today's possible disagreement between them. Run the hydrate suite
  (`packages/web/vite.config.hydrate.mjs`) and the consistency fuzzer
  (`pnpm --filter @solidjs/web consistency:fuzz`).

### 24. Refresh signatures hashed from a Babel-compatible printer

- **Where.** `crates/solid_syntax/src/babel.rs` (1,774 lines), used by
  `crates/solid_semantic/src/refresh.rs:181, 228`. `DESIGN.md:950` lists it.
- **Legacy.** Each component's signature is the xxHash32 of `@babel/generator`'s output for it,
  reproduced by a printer kept only for that.
- **Clean.** Hash the component's text as the kernel prints it (`solid_kernel::print`), or hash
  its source span with comments normalized.
- **Output change.** Every signature string in the `refresh` and `vite/client-dev` ledger cells of
  files with components.
- **Risk.** Medium. The runtime only compares signatures within one HMR session
  (`babel.rs:3-5`), so one upgrade costs one remount per component, once. It deletes 1,774 lines.

### 25. Babel's `filterChildren` count of whitespace text

- **Where.** `crates/solid_plan/src/component.rs:473-480` (`filtered_children`),
  `crates/solid_plan/src/lib.rs:366, 710-713` (`several_children`), and
  `crates/solid_plan/src/build.rs:779, 2199` (`significant_children`).
- **Legacy.** Following Babel, whitespace text that does not start with a line break counts as a
  child even though it renders nothing. That count decides `memo` wrapping of component children
  and the `<!--$-->`/`<!--/-->` boxing of holes in hydratable SSR (`DESIGN.md:393-402, 505-514`).
- **Clean.** Count the children that render.
- **Output change.** Hydratable SSR markers and component-child memos in modules with such
  whitespace.
- **Risk.** High. Hydration walks the markers on the client, so the DOM's hydration walk must
  change in the same step, and Babel's output would then differ (Babel parity is not a
  constraint, `DESIGN.md` Goal, but users mixing the two compilers on one app would break). It
  could also be left as it is.

### 26. Numbering and template order in legacy's lowering order, and `shape.rs` mirroring `build.rs`

**Done in batch 5** (`docs/batch-5-numbering-design.md`, "Implementation"): roots are laid out in
source order (`Plans::order`), captures decided by the plan (`Plans::captures`); `traverse`,
order.rs, both shape.rs, `universal::shape` and the walk-order flags are deleted. Class D's
order.rs refusals went; the four plan guards (declaration pattern, class property key, class
property arrow parameters, class inside a root) went on `rebuild-21-zero-refusals` (C5a-d).

- **Where.** `solid_plan::traverse` and its state (`crates/solid_plan/src/order.rs`, 1,725 lines),
  with the `Lower` and `Inline` traits (`:179, 201`). Each emitter's description of its output:
  `crates/solid_emit_dom/src/shape.rs` (614 lines, "each function here mirrors the one in
  `build.rs` or `build_component.rs`", `:1-7`), `universal::shape`
  (`crates/solid_emit_dom/src/universal.rs:914` on), and `crates/solid_emit_ssr/src/shape.rs`
  (615). Also the walk-order flags `Plans::{deferred_class_arrows, block_class_arrows,
  wrapped_beside_bare}` (`crates/solid_plan/src/lib.rs:101-110`).
- **Legacy.** Generated names (`_el$N`, `_tmpl$N`, `_c$N`, `_ref$N`, `_v$N`), template declaration
  order, delegated-event order and the built-in import order follow the order of legacy's two
  walks over the tree it is rewriting. A nested root lowers where and when its parent's output
  puts it (`DESIGN.md:662-678`). The rebuild replays that order read-only, so every emitter has to
  describe each root's output as a `Shape` that matches what its builder later writes.
- **Clean.** Lay roots out in source order (pre-order over the untouched tree), with names in that
  order and templates declared in first-use order. `Shape`, `Inline` and the replay's walk state
  go. The traversal keeps only what is semantic: where each root's setup goes (in place, hoisted
  before its statement, a class field arrow's body) and Babel's `Scope.push` placement of SSR
  temps.
- **Output change.** Renumbered names and reordered templates in every module with nested roots
  (at least the 924 real inputs counted when nested roots were ported), and in the DOM the
  delegated-event list order. The class D refusals (`cutover.md` §6.4) go, except
  `binding the transform may not see`, which goes with step 23. Review with a normalizing
  diff: rename every generated `_x$N` by first occurrence, sort the template declarations, and the
  diff must be empty. Only renaming and reordering are allowed.
- **Risk.** High in volume, low in semantics. Do it after every other step that depends on the
  order (5, 16, 21), and with CodSpeed watching, because the replay is part of today's
  measured cost.

### 27. SSR props-builder duplication (no output change)

- **Where.** `crates/solid_emit_ssr/src/build_component.rs` (918 lines) mirrors
  `crates/solid_emit_dom/src/build_component.rs` (660). The duplication is deliberate
  (`DESIGN.md:600-604`): "a crate below both emitters would turn the DOM's small builders into
  cross-crate calls on its hot path (the workspace builds without LTO)".
- **Legacy.** Not a legacy quirk. It is the rebuild's price for byte-identical props objects in
  two crates without slowing the DOM.
- **Clean.** One props builder in a crate below both emitters (or in `solid_plan`'s row), with
  `[profile.release] lto = "thin"` (or `codegen-units = 1`) if CodSpeed shows the cross-crate
  calls cost anything.
- **Output change.** None: the snapshot shows 0 moved.
- **Risk.** Performance only. The gate is CodSpeed against `main` (`no-perf-regression`).

### 28. TSRX scanned, projected and parsed twice (no intended output change)

- **Where.** `solid_tsrx::lower::frontend` runs the engine (`crates/solid_tsrx/src/lower.rs:46`,
  `parse_tape`: `tsrx_syntax` scan and projection, then a parse with the engine's own oxc 0.140),
  then `LeafProgram::parse` scans and projects again and parses the scaffold with oxc 0.160
  (`crates/solid_tsrx/src/leaf.rs:30-58`).
- **Legacy.** The same lowering, which the rebuild shares with legacy (`archive/legacy-tsrx-inventory.md`
  §2.4: one projection and one reparse "relative to the engine's internal oxc 0.140 parse").
- **Clean.** One scan, one projection and one parse: the engine accepts the overlay and projection
  `leaf.rs` already computes and returns the tape without parsing, or the scaffold parse with oxc
  0.160 replaces the engine's parse. That needs a change in `tsrx-org/oxc` (pinned at `218e90ed`,
  `crates/solid_tsrx/Cargo.toml:18-24`).
- **Output change.** None intended. TSRX parse error messages may change if the engine's oxc 0.140
  diagnostics give way to oxc 0.160's: the `E:` cells of the 19 TSRX error inputs.
- **Risk.** Low for output (errors only), but it depends on the upstream engine.

### Kept on purpose

- **Taken names** (`crates/solid_semantic/src/names.rs:1-7`). Every binding and reference name in
  the module counts as taken, position-blind, as legacy's `scan_taken_names` does. It is the safe
  choice for names hoisted to module level, and it is simple, so it stays.
- **`hoistProps`'s own counters** (`_m$`, `_P$`, `_d$`, Babel's `_p` sequence; `DESIGN.md:606-612`).
  They are cheap and independent of step 26.

## Feature-cost proof

Migration step 8 (`DESIGN.md:952-954`): "implement one real feature on the new architecture and
record everything it had to touch, against what the same feature touches in legacy". Three
candidates:

1. **A `passes` option on `transform`.** `transform(code, { passes: { lazy, refresh }, … })` runs
   lazy, refresh and JSX on one tree, with one parse, one analysis and one print. Today the Vite
   chain makes three napi calls with three parses and three prints (`corpus/lib.js:53`; the
   `vite/*` tasks). This is the design's own stated payoff (`DESIGN.md:889-890`). Nothing does it
   yet: `solid_compile::transform_module` runs `Jsx` alone (`crates/solid_compile/src/lib.rs:497-504`).
2. **Fragment and spread children inside native elements.** Today this is the compile error
   `solid/fragment-child`, "Fragments and spread children are not implemented yet", in DOM and
   SSR (`crates/solid_emit_dom/src/lower.rs:478`, `crates/solid_emit_ssr/src/lower.rs:528`,
   `spread.rs:318`; legacy `dom/children.rs:413`). The plan already plans them
   (`PlanNode::Fragment` among an element's children), and universal output already lowers them
   (`crates/solid_emit_dom/src/universal.rs:679-683`). This one is visible to users.
3. **A first `transform` warning.** For example, `solid/static-marker-unused` for `/*@static*/` on
   an expression that is already static, which the JSX facts know (`marked`, `dynamic`).
   `DESIGN.md` Goal says "a new warning is one `Diagnostic`". But `TransformResult` has no field for
   warnings (`src/options.rs` on lane 2 host), and the host prints only the directives pass's
   (`src/rebuilt.rs:119-122`), so a public result field has to come first.

**The best proof is candidate 1.** It exercises the claim the layering was built for: a pass is
one `Pass` and runs in every host with no new export, parse or wiring. Its benefit can be
measured (two parses and two prints fewer per module in Vite dev). It is opt-in, so no existing
outcome moves: the snapshot and the ledger hold, and new tasks record the new path.

### What candidate 1 touches

| | Rebuild (now) | Legacy |
| --- | --- | --- |
| napi option | `src/options.rs` (lane 2 host): a `passes` field on `TransformOptions` | `src/options.rs` and `src/legacy.rs` (the same field, converted to legacy's `CompileOptions`) |
| JS types | `types.d.ts` (`TransformOptions.passes`). Public API: flag it to the maintainer first | the same |
| Host decoding | `src/rebuilt.rs:161-314`: decode `passes` into `solid_compile::TransformOptions` | `crates/solid_legacy/src/node_adapter.rs` / `config.rs` (`core_options`) |
| Pipeline | `crates/solid_compile/src/lib.rs:312-329, 412-527`: `transform_module` builds `[Lazy?, Refresh?, Jsx]`, ORs their `needs()` (`crates/solid_passes/src/lazy.rs:28`, `refresh.rs:80`, `jsx/mod.rs:40`) and gives one `analyze` call `Options { refresh: refresh.analysis(), … }` (as `transform_refresh` does at `:150-174`) | `crates/solid_legacy/src/compiler.rs:223-251, 338-492` (`compile_for_node_adapter`, `compile_program`): lazy and refresh must run on the `Program` before the mode transform |
| The passes themselves | no change: they are `Pass` implementations already (`crates/solid_passes/src/lib.rs`) | `lazy.rs:49-95` and `refresh/mod.rs:61-121` each parse and print in one function. Both must be split into a tree-level transform and a string wrapper. `refresh/transform.rs` too |
| Imports and names | `PassCx`'s shared `Names` and `Imports` (`DESIGN.md:142-159`) already merge across passes | no shared allocator: names are invented in four places (`dom/ids.rs`, `universal/helpers.rs`, `ssr/props.rs`, `refresh/transform.rs`, per `DESIGN.md:142-144`), and each transform prepends its own helpers. Refresh's imports and the JSX transform's would need one prelude and one taken-name set |
| The JSX pass on a changed tree | the open question: plans and extents come from the untouched tree, and refresh moves component declarations and wraps them in generated calls (`NodeId::DUMMY`). Test that `solid_plan::traverse` and the splicers handle a generated wrapper around a root before anything else; `crates/solid_compile/tests/spans.rs` already shows they do not depend on spans | every mode transform (`dom/`, `ssr/`, `universal/`) re-scans bindings with its own `shared/bindings.rs` scope stack, which would now see refresh's output. All three are affected |
| Harness | `crates/solid_diff/src/tasks.rs`: tasks `vite/client-dev-one-call` and `vite/ssr-one-call` | the same, plus the legacy-vs-rebuild comparison while both exist |
| Ledger | `corpus/lib.js`: optional new tasks | the same |
| Count | 6 files in 3 Rust crates plus the host and the JS types; 0 emitter files | 9 or more files, including refactoring two pass entry points, a shared name allocator and the three mode transforms' binding scans |

Record the actual list in the commit that lands it. That list is the proof.

Done as a prototype on `rebuild-feature-passes`: `docs/feature-cost-proof.md` has the actual
list, the correctness check against the chain and the measurements. Two rows above turned out
wrong: the JSX pass needs a second analysis after refresh, and legacy's binding scans help it
here rather than hurt it.
