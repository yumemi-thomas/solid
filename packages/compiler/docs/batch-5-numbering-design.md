# Batch 5 design: source-order numbering (simplification step 26)

Status: implemented on `rebuild-20-batch5` (C1-C4, C6), see **Implementation** at the end;
C5a-d and `fragment inside a condition branch` on `rebuild-21-zero-refusals`
(`legacy-removal.md`, Progress). Base `origin/rebuild-18-simplify3-landed` (e9939c399). It assumes batch 4
(`rebuild-simplify-4`) lands first (§8). Line numbers are at e9939c399, under
`packages/compiler/`.

Step 26 (`docs/simplification.md:409-433`) says: "Lay roots out in source order (pre-order over
the untouched tree), with names in that order and templates declared in first-use order.
`Shape`, `Inline` and the replay's walk state go." Batch 3 deferred it because `shape.rs` also
feeds `solid_plan::traverse`, and `traverse` decides more than numbering
(`docs/simplification-batch-3.md:256`). This document says what `traverse` decides, which of
those decisions are semantic, where each one moves, and how to prove that the rest is only
renaming.

## 1. What `shape.rs` and `traverse` decide today

### 1.1 The pieces

- **`solid_plan::traverse`** (`crates/solid_plan/src/order.rs:328-413`, 1,718 lines in the
  file). It replays legacy's two walks, the transform walk and the deferred walk
  (`order.rs:1-24`), read-only on the untouched tree. When it reaches a root it calls
  `Lower::lower(key, placement, shape, inline)` (`order.rs:179-197`). The emitter lays the
  root out, allocating names from the module's single `Names`, and returns a `Shape`
  (`order.rs:120-153`). A `Shape` says where the root's source expressions end up in its
  output: under which generated functions (`Out::Function`), statements (`Stmt`), copies
  (`Out::Clone`) and synthesized roots (`Out::Root`). The walk then continues *through that
  shape* (`walk_out`, `order.rs:1059-1127`), so nested roots are met in legacy's output order.
- **Fast path** (`order.rs:339-357`). The full walk is skipped when no root is nested, no root
  captures `this`, and the out-of-order flags are off. Then roots are laid out from
  `Plans::top_level`, which is already in source order. **So modules without nested roots,
  captures or class-arrow quirks are already numbered in source order. Batch 5 moves none of
  them.**
- **The shape mirrors.** `crates/solid_emit_dom/src/shape.rs` (614 lines; `:1-7`: "each
  function here mirrors the one in `build.rs` or `build_component.rs`"),
  `crates/solid_emit_ssr/src/shape.rs` (615 lines, same contract, `:1-7`), and
  `universal::shape` (`crates/solid_emit_dom/src/universal.rs:892-988`). They are called only
  from the `Lower` impls: DOM and universal at `crates/solid_emit_dom/src/lib.rs:764-792`, SSR
  at `crates/solid_emit_ssr/src/lib.rs:594-651`. When a root holds no other root, only
  `has_setup` matters (`shape::setup_only`, dom `shape.rs:59-68`; SSR inline at
  `lib.rs:627-641`).
- **`Inline`** (`order.rs:199-210`, `InlineWalk` `:225-281`). Universal output re-enters the
  traversal in the middle of a parent's layout (`universal.rs:832-848`, called from the hole
  layout at `:770-784`). Legacy's universal transform lowers the roots in a static attribute's
  value, a ref, a hole and a spread child while it lowers their element.
- **Order flags on `Plans`** (`crates/solid_plan/src/lib.rs:105-114`):
  `deferred_class_arrows`, `block_class_arrows`, `wrapped_beside_bare`, set in
  `solid_plan/src/build.rs:161-176` and `:2425-2445`. They exist only to turn off the fast path.

### 1.2 What the traversal decides

| # | Decision | Where | Semantic? | Who reads it |
| --- | --- | --- | --- | --- |
| D1 | **Root layout order**, and with it every inter-root name number (`_el$N`, `_tmpl$N`, `_c$N`, `_ref$N`, `_v$N`, `_o$N`, `_self$N`), because names are allocated during layout (`emit_dom/src/lower.rs:188, 436, 520, 583-614, 689, 724, 786`; `lib.rs:806`) | `lower_key` pushes `order` (`order.rs:868`) | no | names |
| D2 | **Template registration order**: declaration order and which registration wins the dedupe (name, `flag`, error `span`). See `register`, `emit_dom/src/lib.rs:796-816`, and `register_as_written`, `emit_ssr/src/lib.rs:486-503` | D1 | mostly no (see R3) | prelude, `validate` (`emit_dom/src/lib.rs:739-747`) |
| D3 | **Delegated-event order** (`emit_dom/src/attrs.rs:440-441`) | D1 | no: one listener per distinct type | `_$delegateEvents([...])` |
| D4 | **SSR bare-temp declaration order**: `RootLayout::order = layout.roots.len()` (`emit_ssr/src/lib.rs:608, 645-647`, read by `passes/src/jsx/ssr.rs:284, 293`) | D1 | no: `var` hoisting | SSR splicer |
| D5 | **First error reported** (the first root to fail in layout order). "Errors are reported in that order too" (`DESIGN.md:696`) | D1 | diagnostics only | host |
| D6 | **`this` captures**: one `_self$` per group of capturing roots, allocated before the first root's names (`order.rs:844-866`). Placement is `FunctionTop`, `BeforeStatement`, `Wrap` or `ArrowField` (`order.rs:303-313`; `place`/`enter_function`/`leave_function`/`after_statement`, `:780-811`; `:893-904`) | walk frames | **yes** | DOM splicer `passes/src/jsx/dom.rs:110-133`; SSR splicer `jsx/ssr.rs:83-95, 217-235`; `this_names` (`emit_dom/src/lib.rs:714-737`, `emit_ssr/src/lib.rs:561-577`) |
| D7 | **Universal `this` tag capture**: a nested root's own `this` tag is captured only when the root is laid out inline (`order.rs:844-847`, `EmitOrder::captured_tags`; plan side `Plans::this_tags`, `solid_plan/src/build.rs:2489-2499`) | inline walk | **yes** | `emit_dom/src/lib.rs:731-735` |
| D8 | **Which roots are laid out at all.** A root under a source expression that the parent's shape leaves out (SSR handlers and `prop:` values; the third element of a `[handler, data]` array, probe `dom-nested-dropped.tsx`) is never reached, so it is never laid out and never spliced. The splicers rely on this: `debug_assert_eq!(spliced, layout.roots.len())` (`jsx/dom.rs:73-78`, `jsx/ssr.rs:121-126`) | walk reach | **yes** | splicers |
| D9 | **Refusals that exist only because of the replay**: `output shape mismatch` (`order.rs:269, 1072, 1157`), `this capture left unplaced` (`:393`), `JSX dropped from the output` (`:398`), `unplanned root` (`:840`), `a root whose value is a root as written` (`:964`), `JSX in a copied expression` (`:1079`), `JSX in a generated declaration` (`:1394`, DOM only), `function in a computed method key` (`:1649`). Plan-side guards for the same walk: `JSX in a declaration pattern` (`build.rs:178-189`), `JSX in a class property key` (`build.rs:2405-2420`, `precheck.rs:295`), `JSX in a class property arrow` (`build.rs:2446-2453`), `JSX in a class inside a root` (`build.rs:2471-2477`), `this as a nested root's own tag` (`show.rs:405-415`). This is cutover class D (`docs/cutover.md` §6.4) | — | refusals | coverage |
| D10 | **Universal `LoweredCallee`**: a parent's layout reads the nested root's layout (`lowered_callee`, `universal.rs:791-792, 821-830, 851-866`), so the child must be laid out first. This is the only layout→layout dependency between roots. DOM and SSR layouts never read another root's layout. The DOM builder reads them at build time (`build.rs:1186-1191`) | inline walk | output shape | universal build |

**What the traversal does not decide.** `Placement` is passed to `Lower::lower` but both
emitters ignore it (`_placement`: `emit_dom/src/lib.rs:774`, `emit_ssr/src/lib.rs:603`). Where
a root's setup goes is decided again by the splicers from the built output: `take_returned`
(`emit_dom/src/build.rs:298`, used at `:753, 1290, 2053, 2115, 2123`), `var_inits`
(`jsx/dom.rs:206-262`), and SSR's `Scope.push` placement (`emit_ssr/src/hoist.rs`). So the
evaluation order of generated code does not depend on the traversal. **Only D6, D7 and D8 are
semantic. D1-D5 are numbering and ordering.**

### 1.3 `<Show>` lowering placement

A lowered `<Show>`'s consequent is a root that no source node holds: `RootKey::ShowBody {
show }` or `ShowCallbackBody` (`solid_plan/src/lib.rs:142-146`). It appears in the parent's
shape as `Out::Root(key)` (dom `shape.rs:31-33, 167-240`; SSR `shape.rs`). The traversal lays
it out where it meets that `Out::Root` (`order.rs:1108-1125`), or inline in universal output
(`Inline::root`, `universal.rs:778, 843-848`). Its *placement* in the output is the builder's:
the ternary is built from `when`/`fallback`, and the consequent is built as `ShowBody` where the
output puts it (`DESIGN.md:510-520`). Only its number depends on the traversal.

### 1.4 SSR's use

SSR runs the same `traverse` with `Mode::Ssr` (`emit_ssr/src/lib.rs:553-559`). It differs in
two ways (`order.rs:127-153, 155-165`, `DESIGN.md:718-724`). First, setup in an expression is a
sequence, not an IIFE. Second, a class property arrow's expression body is lowered at the field
and a block body waits (`block_class_arrows`). It also has the module-level capture arrow that
"takes" a statement root's setup (`took_setup`, `order.rs:905-922`, `deferred_bodies`). The
shape only steers which roots are met when. The SSR splicer re-derives the temp placement on its
own (`DESIGN.md:777-790`), and `hoistProps` numbers `_p`/`_m$`/`_P$` in its own post-order walk
with its own counters (`emit_ssr/src/hoist.rs:18-31`). **`hoistProps` is outside batch 5.**

### 1.5 What depends on it

- Emitters: the `Lower` impls, `shape.rs` ×2, `universal::shape`, and the universal inline hooks
  (`lower.rs:15-20, 74, 110-117, 155`; `universal.rs:832-848`).
- Splicers: `layout.captures` and `this_names` (D6, D7), and the reach invariant (D8).
- Tests and harness: `solid_plan/tests/build.rs:99-100`. The nested-root probes in
  `crates/solid_diff/probes/` (`dom-nested-*`, `ssr-nested-*`, `dom-show-capture-order`,
  `refresh-shell-nested`). `crates/solid_diff/tests/control.rs` (rebuild ≡ legacy unless
  `intended_change`, `:44-`). The committed `crates/solid_diff/snapshot.tsv`. The fuzz gate
  (`crates/solid_fuzz`, `KNOWN_LEGACY`). The Babel parity ratchet (`__tests__/parity.test.js`;
  its harness already renames generated identifiers by first occurrence,
  `__tests__/parity/harness.js:494-508`, so it should not move, which is worth checking).
- Performance: the replay is part of today's measured cost (step 26 "Risk"). On the fast path it
  costs nothing.

## 2. The rule

> **Roots are laid out one after another in source order:** the pre-order position of the JSX
> node each root stands for in the untouched module. A nested root comes after the root that
> holds it, and before that root's later siblings. A lowered `<Show>`'s consequent stands at its
> `<Show>` tag, right after the root holding the `<Show>`. A callback body stands at the body's
> JSX. A root that its parent's output drops (an SSR event handler, a `prop:` value in SSR, an
> extra element of a `[handler, data]` array) is not laid out. Each root allocates its generated
> names while it is laid out, in the order its layout already uses (unchanged). A `_self$` is
> allocated just before the names of the first root that captures into it. So `_x$N` counts, per
> base name, across roots in source order. Templates are declared in first-registration order and
> delegated events are listed in first-registration order, which therefore follow source order
> too. The first error is the first in source order.

**Why source pre-order, and not emission order** (the order names appear in the printed output):

1. It is a property of the plan alone. It needs no output shape, which is exactly what we are
   deleting. Emission order would need numbering after splicing: a rename pass over the built
   AST, still dependent on the output's shape and on hoisting.
2. It is the same in every mode. DOM, SSR, universal and dynamic number the same roots in the
   same order.
3. It keeps legacy's main invariant, "nested roots always number after their containing root"
   (`docs/archive/legacy-dom-inventory.md:127`). Only sibling order among nested roots changes (legacy:
   output order, e.g. events reversed, `archive/legacy-dom-inventory.md:122-124`), along with hoisted
   setup lowered at list end and the class-arrow quirks. That keeps the moved set small and
   readable.
4. A reader can apply it by hand: find each `<` that starts a root, top to bottom.

**Intra-root order stays as it is.** Inside one root, names follow the layout as today. That is
legacy's inline order (component children numbered between the parent's,
`archive/legacy-dom-inventory.md:118-121`). Normalizing it touches every `fresh` call in
`emit_dom/src/lower.rs` and deletes nothing. It is not needed to delete `shape.rs` or
`traverse`, and it is listed as a possible later step, not part of batch 5.

## 3. The new design

### 3.1 Data (plan)

```rust
pub struct Plans {
    // new
    /// Every root, in the order the plan created it: source pre-order (§2).
    pub order: Vec<RootKey>,
    /// The `this` captures: which roots share one `_self$`, and where it goes.
    pub captures: Vec<CapturePlan>,
    // deleted: deferred_class_arrows, block_class_arrows, wrapped_beside_bare, this_tags
    ..
}
pub struct CapturePlan { pub roots: Vec<RootKey>, pub site: CaptureSite }
pub enum CaptureSite {
    FunctionTop(NodeId),        // innermost source function or arrow around the roots
    BeforeStatement(NodeId),    // a class method's statement
    Wrap(RootKey),              // a root with no function around it
    ClassArrowBody { arrow: NodeId, root: RootKey }, // DOM: ArrowField; SSR/universal: FunctionTop(arrow)
}
```

- `order` is filled where the plan builder creates a root (`build.rs` `self.root(...)`, before
  `nested_roots`, `:2500-2507`; the `<Show>` roots in `show.rs`). It is not sorted by `NodeId`.
  This keeps it correct for nodes with `NodeId::DUMMY` (refresh, TSRX generated nodes,
  `DESIGN.md:706-716`). A `debug_assert` checks that it is sorted by `(Root::jsx, kind)`
  whenever every id is real.
- `captures` is computed in the same builder walk that already computes `this_sites` and
  `this_capturers` (`build.rs` `owns_this`, `functions`). Capturing roots are grouped by the
  innermost source function or arrow (`FunctionTop`). A class method groups by statement
  (`BeforeStatement`). At module level each root is its own group (`Wrap`). This is
  `order.rs:780-811` restated on the source alone. Generated frames never took a capture
  (`leave_function(entry, None)`, `:795-803`), so nothing is lost. The mode-specific mapping of
  `ClassArrowBody` stays in the emitter (one `match`).
- D7 goes: a nested root's own `this` tag is captured as in the DOM, so `this_tags` and
  `captured_tags` are deleted and the tag `this` joins `this_sites`. This is a behaviour change
  (§5.2).

### 3.2 Driver (emitter side, shared)

```rust
// solid_plan
pub fn layout_order<'p>(plans: &'p Plans, extents: &Extents, dropped: &dyn Fn(NodeId) -> bool)
    -> impl Iterator<Item = RootKey> + 'p;   // `order`, minus roots under a dropped expression
```

Each emitter's `layout()` becomes one loop:

```rust
for key in plans.order {
    if layout.dropped_holds(plans.root(key).jsx) { continue }  // parent laid out first, so known
    if let Some(group) = first_root_of_capture(key) { name it: names.fresh("_self$") }
    layout.roots.insert(key, Lowering::new(self).node(&plans.root(key).node)?);
}
```

- **Dropped roots (D8).** A parent is laid out before its children, so the parent's layout can
  record each source expression it drops (`Layout::dropped: Vec<NodeId>`, checked by extent
  range with `Extents`). The places are few: the SSR handler and `prop:` paths
  (`emit_ssr/src/attrs.rs`), the DOM/universal bound-handler array extra elements
  (`emit_dom/src/attrs.rs`), and SSR's dropped refs (`ssr-nested-ref-dropped.tsx`). Both
  directions are made hard errors:
  - a root laid out but never spliced: the `debug_assert` at `jsx/dom.rs:73`/`jsx/ssr.rs:121`
    becomes an internal refusal in release too;
  - a JSX node met by a splicer with no layout: `layout.roots.get(&key)?` at
    `jsx/dom.rs:163` silently leaves raw JSX today, and becomes an internal refusal.

  A mistake in the dropped list can therefore never ship wrong code. It shows up as a refusal,
  which fuzz and solid-diff count.
- **Universal `LoweredCallee` (D10)** moves from layout to build. The layout records
  `Shape::Thunk`. `universal::build` and `build.rs:828-845` check
  `roots[&child].has_setup()` when they build the hole, since every layout exists by then. That
  removes the only layout→layout dependency, and with it the reason for `Inline`.
- **Errors (D5).** The loop stops at the first error, which is now the first in source order.
  The plan already reports its own errors in source order.

### 3.3 Deleted

| What | Lines |
| --- | --- |
| `crates/solid_plan/src/order.rs` (traverse, `Lower`, `Inline`, `Shape`, `Out`, `Body`, `Stmt`, `Step`, `Placement`, `Mode`, `EmitOrder`) | −1,718 |
| `crates/solid_emit_dom/src/shape.rs` | −614 |
| `crates/solid_emit_ssr/src/shape.rs` | −615 |
| `universal::shape` (`universal.rs:892-988`), inline hooks (`:770-784` walk calls, `:832-848`), `lowered_callee` at layout | ≈ −130 |
| `Lower` impls, `RootLowering` plumbing, `reborrow`, `inline` fields (`emit_dom/src/lib.rs:750-792`, `lower.rs:15-20, 74, 110-117, 155`, `emit_ssr/src/lib.rs:580-651`) | ≈ −150 |
| Plan order flags and class-D guards (`lib.rs:105-114`, `build.rs:161-189, 2405-2453, 2471-2477`, `show.rs:405-415`, `precheck.rs:295`), `this_tags` | ≈ −110 |
| `solid_plan/tests/build.rs` traverse harness (`:95-110`) | ≈ −30 |
| **Total deleted** | **≈ −3,370** |

| Added | Lines |
| --- | --- |
| `Plans::order` and `Plans::captures` in the plan builder | +130 |
| `layout_order` and the drop check (plan), loops in both emitters | +90 |
| Dropped-expression marks in emitters | +40 |
| `LoweredCallee` at build | +20 |
| `JSX in a copied expression` moved to the plan's condition classification (§3.4) | +25 |
| Splicer strictness (both directions) | +20 |
| **Compiler total added** | **≈ +325** |
| Harness: `solid_diff` canonicalizer, `--canonical`, `control.rs` canonical check (§5.1) | +450 (not compiler code) |

Net: about **−3,000 lines of compiler** code, and the "two places must agree" contract
(`DESIGN.md:697-698`) is gone.

### 3.4 Refusals after batch 5

- **Go** (walk artifacts): `output shape mismatch`, `this capture left unplaced`,
  `unplanned root`, `JSX dropped from the output`, `a root whose value is a root as written`,
  `JSX in a generated declaration`, `function in a computed method key`,
  `this as a nested root's own tag`, and the four plan guards (declaration pattern, class
  property key/decorators, class property arrow params, class inside a root).
- **Stay, moved**: `JSX in a copied expression`. This one is semantic, not about order: the
  left of `a && b` is written twice (dom `shape.rs:284, 327`, SSR `shape.rs:344, 360, 603`).
  Legacy lowers the copy as a second root, so one source node would yield two roots. It becomes
  a plan check in `Condition` classification, where the copy is decided. Supporting it (laying
  out a second copy) is a separate decision.
- **Stay**: `binding the transform may not see` (step 23, `build.rs:1859, 1893`).

### 3.5 Modes

DOM, SSR, universal and dynamic share `Plans::order`, `Plans::captures` and the loop. `Mode`
goes. Its two SSR differences were walk-order (`block_class_arrows`) and splicer behaviour
(sequence vs IIFE), and the splicer already owns the latter. Dynamic mode routes each element to
the DOM or universal layout by tag (`PlanOptions::universal_tag`, `lib.rs:61-68`). Foreign
roots are in `order` like any other and are built in their parent (`Plans::built_in_parent`,
`lib.rs:126-133`).

## 4. Migration: commits

The base is batch 4's landed head. Every commit gets the batch-3 gates (§5.3). "Moved" means
`solid-diff --against` the previous commit's snapshot. "Canonical" means the same, with
`--canonical` (§5.1).

| # | Commit | Output moved (raw / canonical) | Verify |
| --- | --- | --- | --- |
| C0 | **harness**: `solid_diff::canonical` (rename generated names, sort template/delegate/bare-`var` lists, canonical map multiset); `--record --canonical`, `--against --canonical`; `control.rs` gains `canonical_equal(rebuild, legacy)` | 0 / 0 | self-comparison 0. Unit tests: a random permutation of generated names leaves the canonical form unchanged; swapping two template bodies, swapping two statements, or changing one literal changes it |
| C1 | **plan**: `Plans::order` and `Plans::captures`, computed and asserted (debug, on every solid-diff run) equal to `traverse`'s `EmitOrder.captures` modulo names and to `top_level`-order on fast-path modules | 0 / 0 | solid-diff 0 moved; fuzz 2,000 with the assertion on |
| C2 | **universal**: no `Inline`; `LoweredCallee` at build; nested `this` tag captured as in the DOM (`this_tags`, `captured_tags`, `show.rs` refusal deleted). Still ordered by `traverse` | universal/dynamic modules with inline-lowered nested roots / canonical moves **only** on `this`-tag inputs and the formerly refused `this as a nested root's own tag` | canonical diff lists exactly the `this`-tag inputs; runtime proof §5.2(a) |
| C3 | **the renumbering**: emitters lay out in `Plans::order`, skipping dropped roots; `_self$` from `Plans::captures`. `traverse` still runs first, as a validator, with scratch `Names`/`Imports`; its reach set and refusals are asserted equal to the loop's (hard internal refusal on mismatch) | every module with nested roots, captures, class-arrow or wrapped-declarator quirks (≥ the 924 corpus inputs counted at the nested-root port, plus probes) / **0** | canonical 0 moved on in-repo and corpus; `control.rs` canonical-equal to legacy on all non-`intended_change` inputs; parity ratchet unchanged; fuzz; CodSpeed (temporary double layout on non-fast-path modules is accepted only inside the batch) |
| C4 | **delete**: `traverse`/`order.rs`, both `shape.rs`, `universal::shape`, `Lower`/`Inline` plumbing, `Mode`, `Placement`, order flags; copied-expression refusal moved to the plan; splicer strictness | raw 0 vs C3 on everything previously compiled; **new** outputs for inputs refused by the order.rs refusals (§3.4 "Go", order.rs part) | `solid-diff --against` C3: every moved outcome is `refused → compiled`; each has a probe and a runtime proof §5.2(b); CodSpeed ≤ batch-4 head |
| C5a | plan: JSX in a declaration pattern compiles | new outputs only | probe + jsdom proof (default evaluated once, in order) |
| C5b | plan: JSX in a class property key / decorator compiles (and `precheck.rs:295`) | new only | probe + jsdom |
| C5c | plan: JSX in a class property arrow's params compiles | new only | probe + jsdom |
| C5d | plan: a class inside a root compiles | new only | probe + jsdom, SSR round-trip |
| C6 | **docs + snapshot**: `DESIGN.md` "Order" (`:683-716`), `Lower` block (`:420-445`), SSR §(`:497-509`), universal §(`:814-830`); `simplification.md` step 26 status; `cutover.md` §6.4; `archive/legacy-dom-inventory.md` banner; refresh `snapshot.tsv` ("snapshot S5") | — | `git diff --stat` docs and snapshot only |

The order matters. C1 proves the new data is right while the old machinery still decides. C2
isolates the only intended behaviour change of the core. C3 is the large, mechanical rename,
proved to be **only** renaming, both by its own canonical snapshot and by `traverse` checking
every reach and refusal decision. C4 then deletes code that C3 already made redundant, so any
output change in C4 is a refusal turning into an output, never a renumbering. C5a-d are
independent and can slip to a later batch without blocking the deletion.

## 5. Proof strategy

### 5.1 Pure renumbering: the canonical form

`solid_diff::canonical(outcome) -> CanonicalOutcome`, ported from the parity harness's renamer
(`__tests__/parity/harness.js:494-508`) and extended:

1. Tokenize the output with oxc's lexer, so string and template contents are never touched.
   Classify each identifier matching `^_[A-Za-z]+\$\d*$` (`_el$`, `_tmpl$`, `_v$`, `_c$`,
   `_ref$`, `_o$`, `_self$`, `_p$`…) as generated. Helper aliases `_$name` do not match.
2. Find the **prelude**: template declarations, bare `var` lists with no initializers made only
   of generated names (SSR `Scope.push` declarations), and the `_$delegateEvents([...])` call.
   Rename the generated names by first occurrence **in the body outside the prelude**, to
   `_g1$`, `_g2$`… with one counter per base (`_tmpl$` → `_gt1$`, so bases cannot alias).
3. Sort the template declarations by canonical name, each bare `var` list's declarators, and the
   delegated-event array.
4. Source map: decode the mappings, and for each mapping take the canonical token that starts at
   its generated position. Hash the sorted multiset of `(source, original line, original
   column, canonical token)`. This ignores the column shifts from `_el$9` → `_el$10` and the
   moved template lines.
5. `error`: keep the message. Keep the span only when there is a single error (for D5, see
   §5.2(c)).

A pure renumbering leaves the canonical form unchanged. A layout-order change that alters
behaviour cannot: it would change the body's statement or expression structure, which the
canonical form keeps byte for byte. Two more strong checks come free:

- **C3 against legacy.** `control.rs` already holds the rebuild to legacy. In C3 it switches to
  `canonical_equal(rebuild, legacy)` for every input that is not `intended_change`. The oracle
  that the old numbering came from is still in the tree (`crates/solid_legacy`), so C3 is proved
  against legacy itself, not only against C2.
- **Fuzz.** The legacy run compares canonically from C3 on. `KNOWN_LEGACY` should not grow.

### 5.2 What is not renaming, and its runtime proofs

Runtime proofs follow batches 1-3: the native addon, Node 26, jsdom, the workspace
`solid-js`/`@solidjs/web` (browser conditions). The "before" side is
`SOLID_COMPILER_PIPELINE=legacy` and the "after" side is the default pipeline.

- **(a) C2, universal nested `this` tag.** Before, a nested root laid out by the deferred walk
  keeps `this.Comp` inside a generated getter (`get children() { return
  _$createComponent(this.Comp, …) }`), where `this` is the props object. After, it reads
  `_self$`. Proof: a test renderer from `@solidjs/universal`'s `createRenderer` (a plain-object
  tree). Render a class whose method returns `<A><this.B/></A>`, and assert that the tree
  contains `B`'s output. Before: missing or throws. Same for a `<Show>` callback body with a
  `this` tag (the former refusal).
- **(b) C4/C5, constructs that compiled to a refusal.** Each gets a probe and a jsdom test that
  renders it and checks the DOM. It also checks evaluation order with a log of side-effecting
  expressions in source order: expressions in a pattern default, a computed key, a decorator,
  arrow params. Each SSR-capable probe gets a **hydration round-trip**: render with the SSR
  output (`renderToString`), load it into jsdom, `hydrate` with the DOM-hydratable output, and
  assert no hydration mismatch warning, the same `textContent`, and that event handlers fire. The
  existing `packages/web/test/hydration/*.spec.tsx` suite runs on every commit.
- **(c) First error (D5).** Modules with two failing roots in different nesting may report a
  different first error. The canonical comparison flags exactly these (multi-error inputs). Each
  one is read, and it must be the first error in source order. They join `intended_change`'s
  `first_error` list (`control.rs`, "Step 5").
- **(d) Template dedupe (D2).** Two registrations with equal markup but different `flag`
  (`importNode`/SVG wrapper, `emit_dom/src/lower.rs:255-266`) would make the winner depend on
  order, so the runtime flag would change. C3 adds a check in `register`: on a markup hit with a
  different `flag`, refuse internally ("template flag conflict"). If solid-diff shows any, the
  dedupe key becomes `(html, flag)`, a separate decision. The `validate` error span (first
  registration) is a diagnostics-only case of (c).
- **(e) Why hydration keys do not move under pure renaming.** DOM hydration claims nodes at
  runtime (`getNextElement`, markers). SSR keys are `_$ssrHydrationKey()` calls evaluated at
  runtime. Neither encodes a compile-time number. They depend only on the evaluation order of the
  generated code, which C3 does not change (§1.2: placement is the splicers'). The round-trip
  suite (b) and `__tests__/ssr-hydratable-fixtures.test.js` /
  `dom-hydratable-fixtures.test.js` check it anyway.

### 5.3 Per-commit gates (as in batch 3)

`solid-diff --record` with the previous binary, then `--against` and `--against --canonical`
with the new one (in-repo and corpus, about 360,000 outcomes). Fuzz gate
(`cargo test -p solid_fuzz`, seed 0x5eed, 2,000 iterations). `control.rs`. The touched crates'
tests. vitest on a native release build. The corpus ledger read-only at the end. CodSpeed on C3
and C4.

## 6. Risks

| Risk | How it is caught |
| --- | --- |
| **A dropped root laid out**: unused template, names gap, raw JSX not spliced | Splicer strictness both ways (§3.2) makes it a refusal. C3's `traverse` validator asserts the same reach set on every input. Fuzz |
| **A dropped mark too wide**: a kept root not laid out, raw JSX in the output | Splicer refuses a JSX node with no layout. C3 validator |
| **Capture grouping differs** from the walk's (e.g. a root in a generated getter inside a source function, class static blocks, computed keys) | C1 asserts `Plans::captures` = `EmitOrder.captures` on every input before anything depends on it. Probes `dom-show-capture-order`, `dom-this-*`, `ssr-*this*` |
| **Hydration keys / marker order** | Not compile-time (§5.2(e)). Hydration round-trip and fixtures suites |
| **Template flag conflict** under the new dedupe winner | §5.2(d) internal refusal; zero expected |
| **Source maps**: names change length, template lines move | Canonical map multiset (§5.1.4). `__tests__/ssr-capture-maps.test.js`, `directives-source-map.test.js`, and the `*source-map*` solid-diff tasks, compared canonically |
| **`passes`** (`solid_passes`: dce, lazy, refresh, server_fns, source_names) | They run on the spliced output and allocate with their own `Names` (refresh) or counters (`hoistProps`). None reads the root order. `solid-diff --passes` and `crates/solid_diff/tests/passes.rs` in every commit. `source_names` labels are by binding, not by number |
| **Refresh**: generated nodes with `NodeId::DUMMY` | `Plans::order` is creation order, never a sort by id (§3.1). `refresh-shell-nested.tsx`, `__tests__/refresh-*.test.js`. If the JSX pass ever runs on refresh's output (`simplification.md:514`), order stays defined |
| **TSRX**: projected tree, empty spans | Order is by plan creation on the projected tree (no spans). `crates/solid_compile/tests/spans.rs` (cleared spans give the same code), `__tests__/tsrx-runtime.test.js`, `directives-tsrx.test.js`, TSRX inputs in solid-diff |
| **Babel parity ratchet** moves | Its harness renames generated identifiers already. Run it in C3. Any moved expectation is reviewed as renaming and regenerated in the same commit |
| **Perf**: C3 lays out twice on non-fast-path modules | Only inside the batch. C4 must be ≤ batch-4 head on CodSpeed and `solid-diff --bench` (memory rule: no regression). The new loop is a strict subset of today's fast path plus a drop check, so a speed-up is expected |
| **Universal semantic change (C2)** breaks users relying on the old `this` | Old output was a bug (`this` = props object). Changeset entry. Runtime proof (a) |
| **Batch 4 adds shapes/refusals** that C4 deletes | §8. Rebase C1-C4 on batch 4's head, and check `git log rebuild-simplify-4 -- crates/solid_plan/src/order.rs crates/*/src/shape.rs` before C3 |

**Go / no-go.** Go for C4 (the deletion) only when all of these hold:

1. C3's canonical snapshot against C2 shows **0 moved**, in-repo and corpus.
2. `control.rs` is canonically equal to legacy on every non-`intended_change` input.
3. The C3 validator's reach and capture assertions never fire (fuzz 2,000 and full solid-diff).
4. C2's canonical moves are exactly the `this`-tag inputs, with runtime proof (a) green.
5. CodSpeed on C4 is ≤ the batch-4 head.

Any failure of 1-3 means the new order changes something other than names. Stop and read the
case. Do not widen the canonical form to hide it.

## 7. Effort

| Commit | Effort | Note |
| --- | --- | --- |
| C0 | 1 day | lexer-based canonicalizer, map multiset, tests |
| C1 | 1 day | plan order and captures, assertions |
| C2 | 1-1.5 days | universal build changes, `this` capture, runtime renderer test |
| C3 | 2 days | the loop, dropped marks, validator, reading the canonical and raw diffs (mostly scripted), snapshot |
| C4 | 1.5 days | deletion, copied-expression check in the plan, splicer strictness, proofs for the newly compiled refusals |
| C5a-d | 0.5 day each | probes and jsdom/hydration proofs; optional in this batch |
| C6 | 0.5 day | docs and snapshot |
| **Total** | **≈ 9 days** (7 without C5) | |

## 8. Interaction with batch 4 (`rebuild-simplify-4`)

At the time of writing, the branch's commits touch `solid_plan/src/build.rs` (an object
attribute with JSX is a value, `8a61d663f`), dynamic mode's DOM half (`a2911df29`,
simplification step 19), and host-owned errors (`aeaf5b123`, `solid_compile`). Effects:

- **New nested-root positions** (JSX inside an object attribute value) need shapes in
  `shape.rs` today. Batch 5 deletes those shapes. Under §2 they are simply nested roots in source
  order, with no extra code.
- **Dynamic mode** now uses the DOM's source-name options. That does not touch order, but C2's
  universal change also applies to dynamic's universal half. The dynamic tasks are in every
  gate.
- **First-error inputs**: batch 4's fuzz finding `5eed-1999-first-error` and the step-5 list
  in `control.rs` grow with §5.2(c).
- Ask batch 4 **not** to clear any class-D refusal (`cutover.md` §6.4) by teaching `traverse`.
  Those go for free in C4/C5. Any refusal batch 4 clears in emitters must not add `Out` variants.
  If it does, C4 deletes them, and the cost is a rebase.

## Implementation

On `rebuild-20-batch5`, from `rebuild-19-simplify4-landed` (S4.3, 9a63ce783). "Raw" is `solid-diff
--against` the previous step's snapshot, "canonical" the same with `--canonical`, over the
in-repo inputs and the corpus (360,582 outcomes).

| Step | Commit | Raw | Canonical | What moved |
| --- | --- | --- | --- | --- |
| C1 | 9de1e3bce | 0 | 0 | — |
| C2 | 29961c820 | 2,319 | 40 | universal and dynamic renumbering; canonically universal-this-tags.tsx and universal-this.tsx (17 tasks each) and dynamic-error-inline-then-own.tsx (6, the error: the element's own, as legacy) |
| harness | 6240faa62 | 0 | 0 | the canonical form of a Vite chain's maps (below) |
| C3 | 5d1d94fc0 | 5,492 | 50 | renumbering; canonically the error of dom-removed-nested.tsx (44 tasks) and dom-error-wrapped-declarator.tsx (6 dynamic tasks): the first in source order (§5.2(c)) |
| C4 | 0b6131799 | 35 | 13 | four probes refused until then (each fell back to legacy) now compile; canonically universal-this-tags.tsx in SSR (11) and dom-this-computed-key.tsx's dynamic dev label (2) |
| C6 | S5 | 326 | 326 | probe comments only: every outcome of the six probes whose text changed |

At C4's head, against S4.3: 7,138 raw, 103 canonical, on six probes only (C2's 40, C3's 50,
C4's 13). No corpus outcome moves canonically.

**How it differs from the design.**

- *Captures* (C1). Grouping by the innermost function alone did not match the traversal: an arrow's
  roots join a capture made around it (they read the same `this`); a non-arrow function starts its
  own. With that rule the plan's captures equal the traversal's on every input in DOM and SSR. In
  universal output they differed exactly where C2 changes behaviour.
- *Dropped roots* (C3). The design expected a few marks (SSR handlers and `prop:` values, bound
  handler extras, SSR refs). The validator (and 80,000 fuzz iterations on every task) showed the
  attribute planning drops values in many places (dedupe, special-case properties, class and style
  merging, child properties beside JSX children, folded values, a `<noscript>`'s children in the
  DOM). So each emitter drops every attribute value of an element unless it writes it, and keeps
  what it writes; the innermost decision around a node holds (`Dropped::holds`), and the roots in a
  root left out are left out. Explicit marks remain for a bound handler's extra elements, a
  dropped component ref, a textarea's replaced children, a DOM `<noscript>`'s children and folded
  values.
- *Canonical form.* A Vite chain's map is the passes' maps joined by line breaks; the canonical
  form now canonicalizes the last (the transform's) and keeps the others. The S4.3 canonical
  snapshot was re-recorded with that canonicalizer from S4.3's code.
- *Parity harness.* Its normalization now inlines template declarations of every kind and drops a
  bare `var` of generated names (SSR's `Scope.push` temps): their order followed the numbering, and
  decided the renaming by first appearance. 49 corpus files' Babel verdicts go from `D` to `~`;
  none the other way.
- *`JSX in a copied expression`* (C4) is the plan's for an `<option>`'s value, `selected` or sole
  text; the `&&` left was already kept as written by the plan.
- *Still refused* on this branch: `JSX in a class inside a root` (C5d) and `fragment inside a
  condition branch` (a plan decision about the branch's dynamic value, not a shape; universal and
  dynamic). Both compile on `rebuild-21-zero-refusals`.

**Go / no-go** (before C4): 1. C3 against C2: 0 canonical moves outside the 50 first-error fields
(§5.2(c), each read: the first in source order). 2. `control.rs` compares canonically with legacy
and passes. 3. The validator never fired: in-repo and corpus, the fuzz gate (0x5eed, 2,000), and
seeds 0x1, 0x7, 0xbeef, 0x5eed at 20,000 iterations each on every task. 4. C2's canonical moves
are the two `this`-tag probes plus that first-error field; runtime proof (a) green. 5. C4 is faster
than rebuild-19 (`solid-diff --bench`, best of 5: jsx/dom 239.27 → 230.31 ms, jsx/ssr 261.33 →
251.87 ms, jsx/universal 213.85 → 206.27 ms).

**Runtime proofs** (native addon, Node 26.13, jsdom 25.0.1, workspace `solid-js` and
`@solidjs/web`): (a) universal: `<view make={function () { return <this.Row a={this.a} />; }}>`
in a class method; calling `make` on another receiver, legacy throws "Comp is not a function", the
rebuild renders that receiver's `Row`. C4: universal-this-tags.tsx renders under SSR and hydrates
(nodes adopted, no warning) where legacy's SSR output threw "_v$ is not defined";
dom-nested-class-fields.tsx SSR→hydrate matches legacy's, nodes adopted, no warning;
ssr-root-value-root.tsx and dom-show-body-root.tsx render the SSR values legacy does;
dom-this-computed-key.tsx renders the same DOM.

**Size.** C4 deletes 3,580 lines and adds 220 (order.rs, both shape.rs, `universal::shape`, the
`Lower` plumbing); C1-C3 added `Plans::order`, `capture.rs` and `layout.rs`.
