# Legacy JSX → universal transform: inventory for the render plan

> **Archived.** This inventory describes `crates/solid_legacy`, which was deleted on `rebuild-22-legacy-deleted` (`docs/legacy-removal.md`); the paths and line numbers it cites no longer exist. It still explains why the rebuild does what it does.

This document lists what the legacy universal transform (`generate: "universal"`, and
`generate: "dynamic"`, which routes elements between it and the DOM transform) decides, in what
order, and what shapes its output text. It also says which parts of the current render plan
and emitters the universal transform can consume, and proposes slices for the universal
emitter. It is the universal counterpart of `docs/legacy-dom-inventory.md` and
`docs/legacy-ssr-inventory.md`. Read it with `DESIGN.md`.

Every legacy `file:line` is relative to `crates/solid_legacy/src/` at commit `ebedc2f0c`. The
legacy sources have not changed since `57f438370`, so the lines hold for both. `solid_plan`,
`solid_emit_dom` and `solid_emit_ssr` were being edited while this was written. Rebuild code
is therefore cited by type and function name. Output examples come from
`__tests__/fixtures/universal/*/output.js` and `__tests__/fixtures/dynamic/*/output.js`
(inputs in `packages/babel-plugin/test/__universal_fixtures__` and `__dynamic_fixtures__`).

Claims marked **(unverified)** come from reading the code. No fixture or probe output shows
them; each one is a probe to write first.

## The findings that shape the universal emitter

1. **Universal lowers most nested roots in place, during its parent's lowering.** The DOM
   leaves raw JSX in its output for the deferred walk. Universal calls `visit_expression` (the
   full transform walk) on four kinds of value while it is still building the parent:
   - every static attribute value (`universal/transform.rs:582`);
   - every `ref` value (861);
   - every child expression container, static or dynamic, before wrapping it (1132);
   - every spread child (1015).

   Only these stay raw for the deferred walk:
   - dynamic attribute values (575-580);
   - spread sources and the props after the first spread (709-720, 749-787);
   - component props and children (shared `component.rs:118-122`);
   - fragment expression children (shared `fragment.rs:33-48`).

   So the DOM's `EmitOrder` does not replay universal as it is: `_el$`, `_ref$`, `_c$` and
   `_self$` numbers interleave differently. `__tests__/fixtures/universal/jsxAttributeValues`
   shows both behaviours. The static `data={<span/>}` gets `_el$2` right after its parent's
   `_el$`, while the dynamic one gets `_el$12`, at the end of the statement list. `traverse`
   needs a re-entrant hook: the emitter asks the traversal to walk an expression *now*, in the
   middle of `Lower::lower` (§2.3).
2. **Native elements share nothing with the DOM's templates.** There is no HTML, no walk, no
   template, no event delegation, no hydration, no validation and no attribute
   normalization. Each attribute is a `setProp`-style prop exactly as written:
   - `class`, `className`, `style`, `textContent`, `innerHTML`, `onClick`, `prop:x`, `$key`
     and `_hk` are all plain props;
   - duplicates are kept;
   - the removed 1.x forms (`classList`, `use:`, `on:`…) are not errors (`removed.rs:7-8`).

   The plan's `Element` is DOM-shaped in a few places (§9.2): removed attributes dropped,
   `_hk` dropped, the `children` attribute rules, the textarea refusal, events without a
   dynamic bit, and spread props without folds.
3. **Components, fragments, conditions, `<Show>` and `this` go through the same shared legacy
   code as the DOM.** The only differences are:
   - a dropped component ref still burns a `_ref$` and imports `applyRef` (§3, §10);
   - universal never adds `sourceNames` labels;
   - a fragment array is spanned like the fragment, not like its first child.

   The DOM emitter's component, fragment, condition and Show builders produce the universal
   bytes once their element children are universal layouts.
4. **The `--facts` "other" questions are universal's condition transform asking about JSX it
   has already lowered, and about attribute values it has already folded** (§7). In one case
   the answer differs from the source node's answer. A conditional child whose branch is a
   fragment of static text, `<Show>`'s body included, is *not* memoized in universal, though
   it is in the DOM **(unverified)**.
5. **The corpus exercises universal broadly but shallowly.** `jsx/universal` and
   `jsx/universal/source-map` run on every JSX input. All 3,043 JSX-bearing files under
   `corpus/.cache` compile on legacy universal without an error. But they are DOM code: no
   custom renderer idioms and no inline-ordering stress. `jsx/dynamic` in the ledger routes
   every HTML/SVG tag to the DOM renderer, so on the corpus **no file reaches a universal
   element** (§11). Probes are needed for dynamic mode and for universal option variants.

## 1. Pipeline order

`compile_lowered` (`compiler.rs:338-492`) is the same as for the DOM up to the mode
transform:

1. The `require_import_source` gate (348-361), then TSRX `clear_generated_spans` (363-366).
2. `anchor_coverage_pragmas` (368) and `lower_show` (370-378) run in every mode. `lower_show`
   receives `options.module_name`, so in universal `<Show>` counts as the built-in when it is
   imported from `solid-js`, `@solidjs/web` or the universal module
   (`lower_show.rs:36, 77-110`), or is the unbound built-in. The rebuild already takes this
   module as `PlanOptions::lower_show`.
3. `Generate::Universal` (453-466):
   - `AstUniversalTransform::new` reads only `module_name`, `built_ins`, `static_marker`, and
     `UniversalWrapperConfig` (effect wrapper, `wrap_conditionals`, memo wrapper;
     `universal_wrapper_config`, 597-603). Nothing else reaches it: not `hydratable`, `dev`,
     `source_names`, `validate`, `delegate_events`, `inline_styles`, the omit options or
     `context_to_custom_elements`.
   - `visit_program`, then `prepend_helpers` (`universal/transform.rs:229-313`), then codegen
     (470-481). There is no post-pass: no `validate`, no `hoist_props`, no
     `_$delegateEvents`.
4. `Generate::Dynamic` (396-428). Without a renderer named `"dom"` (`dom_renderer`, 614-616)
   it is exactly universal: same constructor and same calls, and every other renderer entry
   is ignored. With one, `AstUniversalTransform::new_dynamic` (171-227) embeds an
   `AstDomTransform` (§8), and `prepend_helpers` can fail with a DOM `validate` error
   (259-262, read back at 418-420).

Inside the transform, `VisitMut` comes from the same macro as the DOM
(`shared/transform.rs:530-571`, `impl_jsx_visit_mut!(AstUniversalTransform)` at 873). So
statement lists, functions, arrows, class elements and static blocks drive exactly as in the
DOM:

- `visit_program` (`shared/transform.rs:366-369`) runs `scan_taken_names` and
  `scan_builtin_shadowing` (`JsxTransform::scan_taken_names`, 836-847; in dynamic mode also
  for the embedded DOM table), then `process_statements(program.body)`.
- `process_statements` (`universal/transform.rs:1591-1648`) is a line-for-line copy of the
  DOM's (`shared/statements.rs:44-107`):
  - var-init roots hoist their setup (1600-1617) and `return` roots likewise (1618-1629);
  - every other statement is `visit_statement`, then the statement's deferred pass
    (`lower_deferred_statement_jsx`, 1556-1558);
  - bindings are collected **after** the statement (1614, 1632; DOM 69, 89);
  - a class method's capture goes before the statement (1607-1612, 1620-1625, 1633-1638);
  - the container-end deferred pass runs over the new body (1644).
- Deferred lowering is the shared `DeferredJsxLowerer` (`shared/transform.rs:426-476`).
  `body_lowering_settled` keeps its default (true), as in the DOM.

Universal diverges from the DOM in four places:

1. **Inline lowering of nested roots inside a root** (finding 1).
2. **Class properties** (`JsxTransform::lower_class_field_value`, `shared/transform.rs:819-826`).
   Universal just calls `visit_expression(value)`:
   - A JSX value lowers in place: `lower_jsx_element` wraps the setup in an IIFE and
     `finalize_root_capture` adds the capture IIFE. This is the same text as the DOM's
     `statements.rs:350-372`.
   - An arrow value is walked by the ordinary arrow visit (`visit_arrow_function_scope`,
     185-213), parameters included, *at the field*.
     - A JSX expression body stays an expression: `x = () => (() => {…})()`, or
       `() => _$createElement("b")` with no setup. The DOM makes a block,
       `() => { setup; return _el$; }`.
     - A capture made inside goes to the arrow's top (`ensure_arrow_block`), which is the
       same text as the DOM's capture branch.
     - A non-JSX expression body and a block body are lowered at the field too. The DOM
       defers both (`deferred_class_arrows`); SSR defers block bodies
       (`block_class_arrows`).
3. **TS-wrapped var-init roots beside a bare one.** `lower_variable_jsx_initializer`
   (1650-1717) tests `get_inner_expression()` (1664-1671) but lowers only a bare
   element or fragment (`lower_statement_position_jsx`, 1735-1812, no TS peel).
   - In `const a = <p/> as any, b = <i/>;` the declaration has setup, so `a` is neither
     lowered nor visited by the transform walk. The statement's deferred pass lowers it after
     `b` (1601).
   - The DOM visits `a` in place before `b` (`statements.rs:220-226`).
   - If no declarator is bare, the function returns `None` and the statement is visited
     normally, which matches the DOM.
   - **(unverified)**
4. **The inline-lowered root is not a "root".** `jsx_root_span` is still the parent's while a
   nested root lowers inline (`JsxTransform::lower_jsx_element`, 791-804; `is_root` false). So
   `finalize_root_capture` is skipped, and a component tag written `this` in that nested
   root's own tag is captured as `_self$` (`ComponentLower::is_jsx_root_tag`, 1891-1893;
   `component_callee`). The DOM keeps a raw `this` there, because its nested roots lower from
   the deferred walk with no root set. This matters only when the parent's pre-pass did not
   already replace that `this`: a nested root inside a non-arrow function inside the
   parent's static attribute or child **(unverified)**.

## 2. Names and numbering

### 2.1 Generated names

| Name      | Counter                                                                 | Allocated at                                                                                                                                                                                                         |
| --------- | ----------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `_el$N`   | `element_index` (`next_element_id`, `universal/helpers.rs:19-27`)        | Every native element, first thing in `lower_native_element` (`universal/transform.rs:435`), also when the root inlines to a bare `createElement` (413-423). This leaves gaps: `fixtures/universal/attributeExpressions` skips `_el$10`. Also every text node of a multi-child element, after all of that element's children (1036-1046). |
| `_ref$N`  | `ref_index` (`next_ref_id`, 1505-1510)                                   | Element refs that are lvals (not const) or "other" (886, 919). Component refs that are calls (1412) or anything else not passed as is (1440). The last one is allocated **before** `assignment_fallback` can drop the ref (1450-1455), so a dropped ref still uses a number. |
| `_c$N`    | `condition_index` (`ConditionBuilder::next_condition_id`, 1844-1849)     | The hoisted test of a dynamic native child condition only (`universal_child_expression` → `transform_condition`, 1147-1151; `condition.rs:216-236`). Spread getters and component props use inline memos (`_$memo(() => t)()`) and name nothing. |
| `_self$N` | `this_index` (`capture_this_expression`, 1512-1534)                      | As in the DOM: the first `this` the root's pre-pass replaces, before that root's own names.                                                                                                                       |
| `_v$`, `_$p`, `_p$`, `r$` | fixed                                                    | Effect setter parameters (1192-1196, 1222, 1250); component ref method parameter (1406). Multi-slot keys come from `get_numbered_id(i)` (`utils.rs:665`): `e`, `t`, `a`, ….                                    |

Every counter uses `next_unique_local` (`utils.rs:711`), skips taken names, and is per file
(`solid_kernel::Names` reproduces this). In dynamic mode, `_el$`, `_ref$`, `_c$` and `_self$`
all come from the embedded DOM transform's counters (`helpers.rs:23-25`, 1506-1508,
1845-1847, 1520-1522), so the two renderers share one namespace. `Names` already does that.
Universal has no `_tmpl$` and no `_o$`.

### 2.2 Allocation order inside one root

`lower_native_element` (432-526), recursively:

1. The element's `_el$` (435).
2. Its attributes in source order. Without a spread, each goes through
   `lower_universal_attribute` (529-628). With one, through `process_universal_spreads`
   (682-845).
   - Within an attribute, a static value is visited inline (582). Any roots inside it lower
     now, functions included (`fixtures/universal/jsxAttributeValues`: the handler's
     `<div>` is `_el$7`, right after `_el$6`).
   - A ref visits its value inline (861), then takes its `_ref$` (886/919).
   - Dynamic values allocate nothing.
3. Its children in source order (`lower_universal_children`, 937-1104):
   - a native child recurses (980);
   - a component child is lowered whole now (`lower_element`, 993): its `_ref$`s, then its
     element children (shared `component_children`);
   - a fragment child is lowered now (1002), with its element children inline and its
     expression children raw;
   - an expression child is visited (1132) and then, when it is a dynamic condition, takes
     its `_c$` (1148-1150), so the `_c$` comes *after* the JSX inside the condition;
   - a spread child is visited (1015).
4. A `children` attribute, if no child was planned (1029-1034), is planned as an expression
   child.
5. With more than one significant child (`multi`, 1036): a `_el$` for each text run, in child
   order (1040-1046).

The DOM allocates a condition's `_c$` before the JSX inside it, and that JSX's names only
after the root. Universal allocates the JSX first. Text-node ids come after every descendant;
the DOM numbers text walks in document order.

### 2.3 Can the DOM's `EmitOrder` replay be used?

Mostly, through a third `solid_plan::Mode`:

- **Unchanged:**
  - statement processing, var-init/`return` hoisting and the declarator split;
  - the deferred walk over each output in document order, and container-end deferral for
    hoisted roots;
  - function marking, captures, `Placement::Hoisted` and `Placement::InPlace` with the DOM's
    `Shape::in_place` (an arrow called in place);
  - the `Stmt::Var` JSX refusal. Universal's only generated `var` that could hold source JSX
    is an element ref's `_ref$`, and that value was lowered inline before.
- **Different:**
  1. **Class properties:** `Mode::Universal` lowers everything at the field with the
     ordinary walk, so `out_of_order` is always false. In `State::class_field`, a JSX value
     goes `InPlace`, an arrow takes the default `walk_expression(value, false)`, and
     `Placement::of_site(ArrowClassField)` returns `InPlace`. `CapturePlacement::FunctionTop`
     of the class arrow replaces the DOM's `ArrowField`.
  2. **Inline walks:** `Lower::lower` must be able to run the transform walk on one of the
     root's container expressions mid-lowering, with the traversal's live state:
     `lowered`, `marked`, `pending_roots`, `frames`, the pending capture and the error. The
     shape of the change:

     ```rust
     pub trait Lower {
         fn lower(&mut self, key: RootKey, placement: Placement, shape: bool,
                  inline: &mut dyn Inline<Self>) -> Result<Shape, Self::Error>;
     }
     /// The transform walk, now, over `expression` (one of `key`'s containers, or a part of one).
     pub trait Inline<L: Lower + ?Sized> {
         fn walk(&mut self, lower: &mut L, root: RootKey, expression: ExprRef, steps: &[Step])
             -> Result<(), L::Error>;
     }
     ```

     `State` has to stop owning `&mut L`; the walker takes `lower` as a parameter. The DOM
     and SSR implementations ignore `inline`. The cost on the DOM path is one extra argument
     per root, which needs a measurement under the no-regression rule. The universal Shape
     still lists those expressions (`Out::Source`). The deferred walk then finds their roots
     lowered and their functions marked, as legacy's finds nothing raw there.
  3. **Refusals for universal:**
     - a TS-wrapped JSX declarator beside a bare JSX declarator (§1, item 3);
     - a nested root lowered inline whose own tag is `this` (§1, item 4).

## 3. Output shapes per construct

`<T>` means the host's helper, imported as `_$T` (`_$T2` for universal helpers in dynamic
mode, §8).

| Construct | Output | Legacy |
| --- | --- | --- |
| Native element, root | `var _el$ = _$createElement("tag"[, { props }]);` then statements; the value is `_el$`. With no statement beyond the declaration, the root is the bare `_$createElement(...)` call, its `_el$` still used. In an expression, setup goes in `(() => { …; return _el$; })()` (`setup_iife`, `helpers.rs:52-75`; `JsxTransform::lower_jsx_element`, `shared/transform.rs:791-804`). | `universal/transform.rs:381-430, 479-495` |
| Statement order of a root | All declarations first: own, then per child in order (text node `var`s, nested elements' declarations). Then `exprs`: `insertNode` appends in child order, then this element's ref statements, then its `setProp`/`spread` statements, then the per-child `insert` calls and nested elements' `exprs` in child order. Then at most one `effect` for the whole root, last. | 479-525, 1056-1103, 424-429 |
| Native child element | `_$insertNode(parent, _el$N)`; its declarations, `exprs` and dynamics merge into the parent's. | 980-982, 1077-1083 |
| Text | `_$createTextNode("…")`: JSX text trimmed, then entities decoded (959), merged with adjacent text and static expressions (`push_text_plan`, 1815-1824). Single child: `_$insertNode(el, _$createTextNode("…"))`. Several significant children: `var _el$N = _$createTextNode("…"); _$insertNode(el, _el$N);`. The call and statements carry the **parent element's** span (1067). | 954-963, 1066-1076, 1476-1503 |
| Static expression child | `static_jsx_expression(…, bindings)` (strings, numbers, foldable identifiers, unary, template, binary) is folded into text, **unescaped** (1116-1123). | 1108-1123 |
| Expression child | Visited inline, then: not dynamic, `_$insert(el, v[, anchor])`; dynamic, `universal_child_expression`. That is a condition (`transform_condition`, hoisted `(() => { var _c$ = _$memo(() => test); return () => { return …; }; })()`), a zero-argument call reduced to its callee, or `() => { return v; }`. The anchor is passed only when `multi`: the next text or native child's `_el$`, else `null` (1048-1054, 1090-1095). | 1124-1156, 1084-1100 |
| Component child of a native element | `_$insert(el, _$createComponent(…)[, anchor])`, with no thunk; setup wrapped in an IIFE. | 993-999 |
| Fragment child of a native element | Allowed (the DOM errors): `_$insert(el, <fragment value>[, anchor])`. | 1000-1007 |
| Spread child `{...x}` | Visited, then `x`, or `() => { return x; }` when dynamic (checked on the source, marker ignored). | 1008-1025 |
| Static attribute | A property of `createElement`'s second argument, in source order. Valueless → `true`; a string → decoded literal (602-613); an expression → `fold_confident`ed (563-565; `attr_plan.rs:284-321`: whole values, and object property values recursively) and then visited inline (582). Leading comments print with it (`id: /*@static*/ state.id`). | 588-620, 631-646 |
| Dynamic attribute | `effect_wrapper.is_some() && is_dynamic(container, folded value, false)` (566-569). The raw value goes into the root's dynamics. One slot: `_$effect(() => v, (_v$, _$p) => { _$setProp(el, "k", _v$, _$p); })`, where a zero-argument arrow or function IIFE is unwrapped to its callee (1175-1187) and the getter is otherwise concise (`concise_arrow_thunk`, `shared/ast.rs:349`). Several: `_$effect(() => { return { e: v1, t: v2 }; }, ({ e, t }, _p$) => { e !== _p$?.e && _$setProp(el, "k", e, _p$?.e); … })`. | 566-581, 1161-1262 |
| Events (`onClick`) | No event handling: a prop like any other. A function value is static (an init prop); `props.onClick` is dynamic (an effect). | 529-628 |
| `class`, `className`, `style`, `classList`, `textContent`, `innerHTML`, `prop:x`, `on:x`, `use:x`, `$key`, `_hk`, `xmlns` | All props as written, never merged, split or deduplicated (`fixtures/universal/attributeExpressions`: `class` and `className` side by side; `prop:htmlFor` as a key). | 541-546, 631-646 |
| Element ref | TS `as`/`!` dropped (not `satisfies`, 854-860); value visited inline. A non-const identifier or member: `var _ref$ = v; typeof _ref$ === "function" \|\| Array.isArray(_ref$) ? _$ref(() => { return _ref$; }, el) : v = el;`. A const identifier (const or import), function or array: `_$ref(() => { return v; }, el);`. Anything else: `var _ref$ = v; (typeof … ) && _$ref(…);`. Several refs: each group is unshifted, so they print in reverse source order (551-555). | 848-934 |
| Spread on a native element | Each source is passed as is, as the callee of a plain zero-argument call, or as `() => { return x; }` when dynamic (checked with **no** static-marker check, 712). Attributes before the first spread that are static and not `ref`/`prop:` become `_$setProp(el, "k", v)` statements. Later ones, and dynamic ones anywhere, go into running objects as props or getters; a dynamic condition is memoized inline (756-758, unlike the DOM). `ref` and `prop:*` always take the attribute path (745-747): ref statements, `setProp` or the effect. The `children` attribute is just a prop here. One source → `_$spread(el, src, hasChildren)`; several → `_$spread(el, [a, b], hasChildren)`. `hasChildren = !element.children.is_empty()`, whitespace text included (442). | 682-845 |
| `children` attribute (no spread) | The last one wins. A string counts only without JSX children (589-600). An expression is always recorded, but used only when the element has no JSX children (499-505) and nothing was planned (1029). There is no `textContent` reset and no void-element rule. | 557-561, 588-601, 1029-1034 |
| JSX attribute value without braces | Error `Universal JSX attribute values are not implemented yet`. | 621-625, 779-785 |
| Components | Shared `lower_component_with_setup` (`shared/component.rs:68-207`), the same text as the DOM: `_$createComponent(Comp, props)` with exactly two arguments (no `sourceNames`, 39-47), built-ins as `_$Name`, props getters, inline conditions, inlined IIFE getters, `mergeProps`, children getter or array. | 1368-1373, `universal/component.rs:9-35` |
| Component `ref` | Same protocol as the DOM's `component_ref_property` (`shared/refs.rs:36-128`), with one difference. A target that is not a call and has no assignment fallback (`ref={a ? b : c}`) allocates `_ref$N` and sets `uses_apply_ref` **before** being dropped (1440-1455). The DOM returns before both (refs.rs:102-103). TS `satisfies` is dropped here too (`unwrap_ts_ref_value`). **(unverified)** | 1377-1470 |
| Fragments | Shared `lower_fragment` (`shared/fragment.rs:14-79`): `[]`, the child, or an array spanned like **the fragment** (`ModeLower::fragment_array_span` default; the DOM uses the first child's). Element children are lowered inline with their setup in an IIFE (1876-1879); dynamic expressions become `_$memo(thunk)`. | 1472-1474, 1867-1884 |
| Nested roots | Inline: static attribute values, refs, child expressions, spread children (finding 1). Deferred: dynamic attribute values (in the `effect` getter), spread sources and spread-path props, component props and children, fragment expression children. | 582, 861, 1015, 1132; 575-580, 709-720 |
| `<Show>` | Lowered by the pre-pass to `when ? <>children</> : fallback` (or a fragment around it), then an ordinary child expression. Inside a native element its consequent fragment (the plan's `RootKey::ShowBody`) is lowered **inline**, before the condition is wrapped (1132), not deferred as in the DOM. | `compiler.rs:370-378`; 1108-1143 |
| `this` | The shared pre-pass `replace_this_in_jsx_root` (`shared/transform.rs:263-316`) and the shared placements, as in the DOM. The class-field arrow placement differs (§1, item 2). | 1512-1549, 1600-1638 |
| Custom elements | Ordinary native elements: no `_$owner`, no `importNode`, no special child path. | — |
| `innerHTML` / `textContent` | Ordinary props; JSX children are still inserted. | — |
| Effects | One `_$effect` per root (`wrap_dynamics`, 1161-1262), collecting dynamics from the whole native subtree (1082). | 426-428 |
| Memo wrappers | `ConditionBuilder::register_memo` (1835-1842) on entering any condition transform, even when nothing changes (`condition.rs:246-249`); fragment and component children through `memo_wrap_thunk`. | 1826-1854 |

## 4. Helper imports and the renderer module

`prepend_helpers` (229-313) prints one `import { name as _$name } from "<moduleName>";` per
used helper. The order is fixed by code, not by use:

`createTextNode`, `memo` (the wrapper's name), `effect` (the wrapper's name),
`createComponent`, `mergeProps`, `spread`, `insert`, `insertNode`, `setProp`, `ref`,
`applyRef`, `createElement`, then built-ins in first-use order (`register_built_in`,
`universal/component.rs:22-30`).

- Every helper imports from `options.module_name`, whose default is `@solidjs/web`. The
  `jsx/universal` task uses `r-custom`; `jsx/universal/source-map` uses the default.
- A wrapper's local is `_$<wrapperName>` (`effect_wrapper_local`, `memo_wrapper_local`,
  334-342).
- There is no template declaration, no `_$delegateEvents` and no validation.
- `solid_kernel::Imports` handles this with a universal rank table, built-ins ranked last.

Dynamic mode imports are in §8.

## 5. Options that affect universal output

| Option | Effect |
| --- | --- |
| `moduleName` | The import source of every helper; the `lower_show` module. |
| `effectWrapper` (name or off) | The `effect` import name. Off: no attribute is dynamic, so every attribute value becomes an init prop and is **visited inline**, which changes nested-root order (566). |
| `memoWrapper` (name or off) | The `memo` import name. Off: `memo_wrap_thunk` returns the thunk; the `lower_show` gate closes. |
| `wrapConditionals` | Child conditions (1148), spread-prop conditions (756), component props and children (shared), and the `lower_show` gate. |
| `staticMarker` | Classification (`Classify`, 355-357); `fold_confident` (`attr_planner`, 361-371, with `inline_styles: false` and `is_ssr: false`). Spread sources ignore it. |
| `builtIns` | Callee aliasing, the shadow scan, `lower_show`. |
| `lowerShow` | The pre-pass (gated as in the DOM). |
| `requireImportSource`, `sourceMap`, `filename`, `syntax` | As in every mode. Spans matter for `universal/source-map` (§10). |
| `renderers` | Only in `generate: "dynamic"`, and only the entry named `"dom"` (§8). |
| Ignored | `hydratable`, `dev`, `sourceNames`, `validate`, `delegateEvents`, `delegatedEvents`, `omitQuotes`, `omitAttributeSpacing`, `inlineStyles`, `omitNestedClosingTags`, `omitLastClosingTag`, `contextToCustomElements`, `hoistProps`. |

## 6. Static-value timing

Universal has the same timing as the DOM: `CollectAt::StatementEnd`. Bindings are learned
after each statement (1614, 1632). A var-init root's statement is collected after lowering
(1614, as `statements.rs:69`); `return` collects nothing. The binding table is the shared
`BindingTable`, read in three places:

- `fold_confident` (attribute values, every attribute name except `ref` and `children`,
  events included, and spread-path props after the first spread, 776);
- `static_jsx_expression` (child text, 1116);
- `is_const` (element refs 863-864, component refs 1386).

`is_function` is never read (there are no events).

Universal differs from the DOM only in *when* nested roots lower. Inline nested roots are
lowered at their parent's moment, which is earlier than the DOM's deferral, and see exactly
the parent's state, i.e. source order. The fact's rule ("source order, `Unknown` if a binding
of that name is learned later in a list the root is deferred to") therefore stays correct for
universal: at worst it refuses an inline root that would have been fine. The dynamic-mode
embedded DOM table is fed in the same places (`collect_bindings`, `enter_binding_scope`,
`declare_function_params`, 1570-1589; `JsxTransform::declare_function_params`, 860-867).

`solid-diff --facts` does not check static values in universal or dynamic mode: `collect_at`
is `None` for them in `facts.rs` `compare_input`. Adding `"universal" | "dynamic" =>
Some(CollectAt::StatementEnd)` there is the cheapest check that the claim holds.

## 7. The `--facts` "other" questions

`compare_input` (`crates/solid_diff/src/facts.rs`) counts a question as *rewritten* when no
source node at its span has the asked node type. It counts it as *planned* when
`planned_answers`/`folded_answers` answer it. `folded_answers` runs only when `dom_elements`
is set: the DOM modes and `dynamic`, **not** `universal`. The commit log puts the residue in
universal: `a9eb62ae1` ("786 other (the new probes' universal-mode questions)") and
`0fbc73997` ("DOM modes 53 -> 38 each, the rest in modules the plan still refuses"). The
report does not break the residue down per mode; adding `m.mode` to the group key in
`main.rs` (the `rewritten:` grouping) would show it. From the code, universal asks three
kinds of question no source node answers:

1. **Folded attribute values.** `lower_universal_attribute` runs `fold_confident` first and
   then asks `is_dynamic` about the result (563-569). A `{c}`/`{-1}`/`{a + "/p"}` that folds
   is asked about as a `StringLiteral`/`NumericLiteral`/`BooleanLiteral` at the expression's
   span. These answer "not dynamic", like the DOM's folded slots that `folded_answers`
   covers. Fix: run `folded_answers` for `universal` too (without `split_style`, which is
   DOM-only).
2. **Condition branches already lowered.** A child expression is visited (lowered) at 1132
   and only then passed to `transform_condition` (1148-1150). That function probes
   `consequent`/`alternate` and `&&`'s right side with `check_tags: true`
   (`condition.rs:257-265, 335-339`), recursing into nested branches (`inline_branch`). The
   nodes asked about are legacy's lowered output, spanned like the JSX they replace:
   - an element or component → a `CallExpression` (`_$createElement`, `_$createComponent`
     or the setup IIFE) at the element's span, dynamic, as the JSX would be: these
     **agree**;
   - a fragment → `lower_fragment`'s value: `[]` (empty: agrees), a single child's value (a
     `StringLiteral` at the text's span, a raw expression, a call), or an array at the
     fragment's span.

   A non-empty fragment is dynamic as JSX, but its lowered value may not be: text, static
   expressions, arrays of those, and raw JSX left for the deferred walk, which still counts
   with tags. **These disagree with the source answer.** So
   `{cond() ? <>Loading</> : null}` in a native element keeps its ternary unmemoized in
   universal (`Condition::Unchanged`, plain `() => { return …; }`) and memoizes it in the
   DOM **(unverified; first probe to write)**.
3. **Lowered `<Show>` consequents.** The planned answers cover the ternary, the fragments and
   `void 0` at the element's span (`planned_answers`, `Shows`). In universal the consequent
   fragment is already lowered when the condition is probed, so legacy asks about an
   `ArrayExpression`, `StringLiteral` or call. `planned` filters by node kind, so these land
   in "other". The same fragment rule applies: `<Show when={x()}>text</Show>` inside a
   native element is not memoized in universal **(unverified)**.

What the plan must decide for universal is the dynamism of a JSX branch's *lowered value*.
This is a pure function of the fragment's children and the JSX facts:

- an element or component reads as dynamic;
- a fragment reads as follows: 0 children → static; 1 → its child's lowered value; more → an
  array that is dynamic if any child is (a memo call, an element or component call, a nested
  dynamic fragment, a raw expression holding JSX, or a dynamic raw expression).

It belongs in `solid_plan` beside `show::dynamics`, used by `Builder::hole`'s `Condition`
when the plan is built for universal (a `PlanOptions` bit). `--facts` can then answer kinds 2
and 3 as planned.

## 8. Dynamic routing (`generate: "dynamic"`)

**How legacy decides.** There is no per-element choice without a `"dom"` renderer
(`compiler.rs:398` vs 412). With one:

- The universal transform drives the whole walk (`new_dynamic`, 171-227, with the embedded
  `dynamic_dom`).
- `lower_element` (381-430) routes by tag:
  - components go to universal's shared component code, wherever they are;
  - a native tag in the renderer's `elements` goes to `dom.lower_element_with_setup`, with
    `dom.jsx_root_span` set when it is a DOM root (402-409);
  - every other native tag goes to universal's native path.
- The decision is the tag name as written (`element_name`; namespaced `a:b` included),
  compared exactly.
- The DOM side marks an element *foreign* by the same test (`AstDomTransform::is_foreign_element`,
  `dom/element.rs:213-224`, via `renderer_elements`).

**What it emits.**

1. A DOM-routed element produces exactly the DOM transform's output: templates, walks,
   events, `_$delegateEvents`, and hydration and dev when those options are on. Its config
   comes from `dynamic_dom_config` (`compiler.rs:567-595`) and `new_dynamic` (191-224), with
   a few changes:
   - `stateful_property_checks: false`;
   - no `sourceNames` labels;
   - `wrapper_module_name` set to the top module;
   - the renderer's `elements`.
   The DOM's own removed-attribute errors fire (the corpus probe hit 16).
2. Inside DOM output, a foreign element is left as raw JSX (`dom/element.rs:268-278`) for
   universal's deferred walk (`lower_foreign_jsx_statements`, 377-379). This includes a
   component's element child and a fragment's element child that the DOM would otherwise
   lower inline: in dynamic mode they become **deferred** roots, numbered later.
3. **Cross-renderer nesting is an error.** A foreign native child directly in a DOM element's
   children (`dom/children.rs:150-160`, also in static subtrees, `static_template.rs:101-108`)
   raises:

   `"<x> is not supported in <y>.\n      Wrap the usage with a component that would render this element, eg. Canvas"`

   (six spaces). A DOM-routed native child directly in a universal element
   (`universal/transform.rs:984-991`) raises the same message with **eight** spaces.
   Components are the boundary.
4. **Lowering contexts.** Universal's process_statements, class-field rule and statement
   hoisting apply to DOM roots too, since the DOM's are never called. A DOM root in an arrow
   class field is an expression IIFE, not the DOM's block body. Which transform lowers a
   component or fragment depends on its parent: universal for roots and children of universal
   elements, the DOM for children of DOM elements. That decides the component ref quirk (§3)
   and the fragment array span (`dom/condition.rs:63-68` vs the default).
5. **Names** are shared through the DOM counters (§2.1).
6. **Imports.** Universal's renderer-specific helpers get a `2` suffix (`helper_local`,
   315-332): `_$createElement2`, `_$insertNode2`, `_$setProp2`, `_$insert2`, `_$spread2`,
   `_$ref2`, `_$createTextNode2`. They import from the *top* `moduleName`.
   - The shared wrappers (`memo`, `effect`, `createComponent`, `mergeProps`, `applyRef`)
     keep their plain locals. Their flags are moved into the DOM's `template_state`
     (`register_effect` 344-351, `register_memo` 1835-1842, `prepend_helpers` 240-245), and
     universal's built-ins are drained into the DOM's list (249-258).
   - The DOM imports its helpers from the renderer's `moduleName`, and the wrappers,
     `setProperty`, `setStatefulProperty` and built-ins from the top module
     (`import_wrapper_helper`, `dom/template.rs:635-643`).
   - Print order:
     1. `createTextNode2`;
     2. universal's `spread2`, `insert2`, `insertNode2`, `setProp2`, `ref2`, `createElement2`;
     3. the DOM's imports in their fixed order, with the moved wrappers and built-ins;
     4. the DOM templates, the body, and `_$delegateEvents` last.

     `fixtures/dynamic/hybrid/output.js` shows this order.

**What it needs from the plan.**

- A `PlanOptions` renderer table, so that `build` tags each native `Element` with its
  renderer, or plans a foreign one as `PlanNode::Foreign`. The variant exists but is never
  produced today.
- The two nesting errors as plan-level refusals, or as emitter errors with their exact
  messages, in legacy's order (the DOM checks removed attributes over the root's subtree
  first).
- For components and fragments, whether a DOM element or a universal context lowers them.
- Deferral of element children of components and fragments inside DOM subtrees, which
  `traverse` must see as nested roots (an `Out::Root`-like reference in the DOM shape).

**Corpus reach.** With the ledger's `jsx/dynamic` renderer list (`corpus/lib.js`, every HTML
and SVG tag), 3,177 of 3,193 JSX files compile, the rest on removed-attribute errors, and
**none** reaches a universal element. With `solid_diff`'s shorter `DOM_ELEMENTS`
(`tasks.rs`, 73 tags), 39 files reach universal elements and 86 hit the cross-renderer error.
Those come from probes run for this inventory with a copy of the prebuilt `compiler.node`,
whose dynamic and universal paths are legacy.

## 9. Reuse map

### 9.1 Consumable unchanged

- `solid_semantic`: `JsxFacts` classification (`is_dynamic(check_tags, marker)`), `show`,
  `TAKEN_NAMES`, `BUILTIN_SHADOWING`, and `StaticValues` with `CollectAt::StatementEnd`.
- `solid_plan` structure:
  - `Plans`, `Root`, `RootKey` (Show bodies included), `RootSite`, `nested`,
    `this_sites`/`this_capturers`;
  - `PlanNode::{Element, Component, Text, Insert, Fragment}`;
  - `Component` with `Callee`, `PropEntry`, `PropForm`, `ComponentChild` and
    `several_children`;
  - `Fragment`/`FragmentChild`, `ShowTernary`, `ShowCallbackBody`;
  - `Insert` with `InsertKind`, `Hole`, `Condition` and `folded`;
  - `AttrSlot::Inline` and `AttrSlot::Write` (`name` as written, `value`, `dynamic`,
    `marked`, `object` folds for `Fold::Object`), `RefShape`/`RefKind`;
  - `Spread` entries' `SpreadForm::{Raw, Thunk, Callee}`.
- `solid_plan` text helpers: `text::trim_jsx_text`, `decode_html_entities`,
  `decode_jsx_attribute_entities`; `confident::evaluate_confident`.
- `solid_plan::traverse`/`EmitOrder`/`Capture`/`Placement`, with the `Mode::Universal`
  deltas of §2.3.
- `solid_kernel::Names` and `Imports`, unchanged.
- `solid_html`: nothing. Universal writes no HTML. `is_void_element` and `is_child_property`
  are irrelevant to it.

### 9.2 Needs a mode-neutral extension

Each item is computed only under a `PlanOptions` bit, so DOM and SSR planning do no extra
work.

- `Builder::element` attribute rules for universal:
  - every attribute kept in source order, including the removed 1.x forms and `_hk`, with
    no `Element::removed` drop;
  - no textarea refusal, here or in `precheck::literal_textarea_value`;
  - no "JSX in an object attribute" or "object method attribute" refusal (universal passes
    objects whole);
  - the universal `children` attribute rules of §3 (`ChildrenSource::ChildrenAttribute`
    under different conditions).
- `AttrSlot::Event` needs `dynamic` and `marked` bits (or universal plans events as
  `Write`s).
- `SpreadEntry::Prop`'s `SpreadValue::Expression` needs the fold, because universal folds
  spread-path props after the first spread. The spread plan must also say which attributes
  precede the first spread (universal writes those as `setProp` statements) and keep
  `$key`, `ref`, `prop:*` and `children` as universal places them.
- `ComponentRef::Dropped`, in place of `component_ref` returning `Ok(None)`. The DOM and SSR
  skip it; universal burns the `_ref$` and requests `applyRef`.
- A "lowered value dynamism" of JSX branches (§7), used for universal's `Condition`.
- Dynamic mode: renderer tagging and the nesting errors (§8).
- `solid_plan::order`:
  - `Mode::Universal`;
  - the `Inline` hook;
  - the two refusals of §2.3.

### 9.3 Universal-emitter only

- The native element layout: `_el$` allocation, `createElement` init props, the declaration,
  `exprs` and effect ordering of §3, text-node ids and `insert` anchors, `setProp`/`spread`
  statements, the element ref protocol, the `effect` batching shape (a block getter for
  several slots), and the helper rank table with the `2` suffix in dynamic mode.
- The bare-root inlining (`createElement(...)` as the value when there is nothing but the
  declaration).
- Spans: the text node carries its parent element's span, a static `setProp` the
  attribute's, an effect its first slot's (§10).

### 9.4 What universal would duplicate from `solid_emit_dom`, and how not to

Universal's components, fragments, conditions, `<Show>` ternaries, inline and hoisted memos,
thunks, component refs and props objects are byte-identical to the DOM's. In
`solid_emit_dom` that is:

- `component.rs` (`Lowering::component`, `props_objects`) and `build_component.rs`
  (`build_component`, `build_fragment`, `init_property`, `getter`);
- in `build.rs`: `Sources` and `take`, `condition_value`, `memo_thunk`, `not_not`, `thunk`,
  `thunk_with`, `show_ternary`, `assignment_fallback`, `call_named`, `call_with`,
  `parameter`, `named_pattern`, `previous`/`property` for effect batching, and
  `wrap_for_effect`/`concise_thunk`;
- in `shape.rs`: `component`, `children`, `fragment`, `split_node`, the condition and
  Show helpers;
- the `jsx` pass splicer (`solid_passes/src/jsx/dom.rs`: `Splicer`, `Captures`, site
  placement).

That is roughly 1,500-2,000 lines. SSR mirrored about 1,200 of them
(`solid_emit_ssr/src/build_component.rs`, `component.rs`, `condition.rs`) because its call,
ref setup and children differ. Universal's do not differ.

Options, in the order I recommend:

1. **Universal as a module of the DOM emitter crate** (`solid_emit_dom::universal`; rename
   the crate later if wanted). The element lowering is the universal module's; every
   non-element layout and builder above, `Sources`, the shapes and the splicer are called
   directly inside the crate. That means no cross-crate calls, so nothing changes on the DOM
   hot path even without LTO, and no mirrored code. Dynamic mode falls out: one `Lowering`
   state holds both element lowerings and dispatches by the plan's renderer tag, sharing
   `Names`, `Imports` and the traversal. This is what legacy does with
   `AstUniversalTransform::dynamic_dom`, without trait objects. The cost: the crate table in
   `DESIGN.md` lists `solid_emit_universal` as a sibling, and that row changes (the user
   decides). The DOM-only `Lowering::node` gains one match arm or flag to choose the element
   lowering. That has to be measured on `benches/compile.rs` and with the `jsx/dom`
   best-of-15 timing before merging, under the no-regression rule.
2. **A crate below the emitters** (`solid_emit_js`: AST builders and the component, fragment,
   condition and Show layout and builders), with every builder generic or `#[inline]` so it
   is instantiated in each emitter crate rather than called across crates. This keeps the
   crate table's spirit, and SSR could adopt the parts it shares. It costs a refactor of
   `solid_emit_dom` before universal can start, a careful audit that no hot builder stays
   non-inline, and the same measurement. Dynamic mode then needs a router above both
   emitters (in `solid_passes`), with the universal emitter calling DOM element lowering
   through a trait object: cross-crate dispatch on the dynamic path only.
3. **Mirror, as SSR did.** About 1,500 duplicated lines, and dynamic mode becomes a third
   copy of the routing. Not recommended: unlike SSR, universal's copies would be identical,
   so the mirror buys nothing.

## 10. Risks and quirks, ordered by expected effort

1. **Inline nested-root ordering (largest).** It needs the `traverse` re-entrancy (§2.3),
   a universal `shape.rs` that lists inline and deferred positions exactly, and probes for
   every inline site × every deferred site × statement and expression roots. It also
   interacts with `this` captures inside functions in static attributes.
2. **Condition memoization over lowered branches** (§7). It is a plan decision with a
   behaviour difference from the DOM. Getting it wrong silently flips `_c$` hoisting and
   `memo` imports. `--facts` can check it once the plan answers kinds 2 and 3.
3. **Dynamic mode.** Two element lowerings in one traversal, foreign elements deferred out
   of component children inside DOM subtrees, which transform owns each component and
   fragment, the two nesting-error messages, and the split import blocks. The corpus does
   not reach any of it with the ledger's list (§8), so it is all probes.
4. **Universal attribute planning.** Raw attributes with no DOM normalization, the
   `children` attribute rules, the spread-path split (before or after the first spread,
   `ref`/`prop:` exceptions, fold after spread, marker ignored on sources), and
   `hasChildren` counting whitespace text.
5. **Source maps** (`universal/source-map`). Generated spans differ from the DOM's: the text
   node uses its parent's span (1067); inserts use the container's; a static `setProp` uses
   the attribute's; the `createElement` declaration uses the element's; a multi-slot effect
   uses its first slot's (1210-1212); a fragment array uses the fragment's. All are cheap to
   copy but each one has to be right.
6. **Text runs.** Merging folded static expressions with adjacent text (1121); `significant`
   counted before merging (947-1027), so `Hi{"<x>"}` is one text node with an id; anchors
   picked after merging (`multiExprTogether`: both inserts anchor on the same text node).
   Whether universal's `significant` equals the plan's `several_children` (Babel's
   `filterChildren`) is **unverified**. Universal counts non-empty trimmed text; Babel's
   rule differs on pure-whitespace runs.
7. **Small refusals to carry** (§2.3, §1):
   - a TS-wrapped var-init root beside a bare one;
   - `this` as a nested inline root's own tag;
   - a dropped component ref (until `ComponentRef::Dropped` exists).
8. **Effect wrapper off** changes the nested-root order (every attribute is visited inline).
   No corpus task covers it.
9. **The imports' `2` suffix is not collision-checked** in legacy (a module that spells
   `_$insert2` shadows it). Copy it as is.

## 11. Proposed slice order for the universal emitter

Inputs: `solid_diff` runs `jsx/universal` (`moduleName: "r-custom"`), `jsx/universal/source-map`
(default module) and `jsx/dynamic` (`moduleName: "r-custom"`, a `dom` renderer with
`tasks.rs`'s 73 `DOM_ELEMENTS` from `@solidjs/web`) on every non-script input. The ledger has
`jsx/universal` and `jsx/dynamic` (`corpus/lib.js`). There is no universal task for
`effectWrapper`, `memoWrapper`, `wrapConditionals`, `staticMarker`, `builtIns` or
`lowerShow`.

The cumulative counts below come from a read-only probe over `corpus/.cache`: 3,545
`.jsx`/`.tsx` files, of which 3,043 hold JSX. Each file's features were detected with
`@babel/parser` and a rough `isDynamic`, and a file counts once every feature it uses is in
the slices so far. They are **files fully covered under a heuristic**, not `solid-diff`
results. They ignore the plan's existing refusals (TSRX, Show callback limits, coverage
pragmas…) and the extra inputs `solid-diff` adds (fixtures, this repository's code,
probes). Feature counts: components 2,611 files; native elements 1,639; attribute
expressions 934, dynamic 671; child expressions 906, conditions 237; deferred nested roots
764; inline nested roots 195; `<Show>` 265; refs 101; spreads 73; `this`/class fields 1.

| Slice | Content | Files covered (cumulative) |
| --- | --- | --- |
| 0 | Groundwork: `Generate::Universal` in `solid_compile`/`solid_passes::jsx` and the host's `try_transform`, the universal import ranks, `Mode::Universal` in `traverse` (class fields), the plan's universal attribute bit, the crate decision of §9.4. | 0 (refusals only) |
| 1 | Static native roots (`createElement` init props, folded and string attributes, text nodes, nested natives, bare-root inlining), components and fragments through the shared builders, every root site. | 1,453 |
| 2 | Child holes: static and dynamic `insert`, anchors and text ids, zero-argument callees, hoisted `_c$` conditions (with the §7 lowered-branch rule), spread children, fragment children. Holes holding JSX are still refused. | 1,741 |
| 3 | Dynamic attributes: the `effect` batch, one slot and several. | 1,954 |
| 4 | Element refs. | 1,986 |
| 5 | Spreads on native elements. | 2,023 |
| 6 | Nested roots in deferred positions (component props and children, fragment holes, effect values, spread props): the universal `shape.rs` and the DOM traversal as it is. | 2,592 |
| 7 | Nested roots lowered inline: the `Inline` hook, static attribute values, refs, holes, spread children. | 2,777 |
| 8 | `<Show>` (bodies inline in native holes), Show callbacks. | 3,042 |
| 9 | `this` captures and class-field arrows. | 3,043 |
| 10 | Dynamic mode: renderer tagging, the shared lowering state, foreign deferral, nesting errors, split imports. | Ledger: none of its files reach a universal element. `solid_diff`: about 39 files reach universal elements and 86 the nesting error. |

Slices 6 and 7 can swap. Slice 7 is the riskier one; slice 6 alone is the larger gain.
Slice 1 is the cheapest place to settle the §9.4 question, because it is the first to need
the component builders.

**Probes to add** (`__tests__/parity` style, run in `universal` and `dynamic`):

- inline-versus-deferred ordering at every site (static, dynamic and handler attribute JSX;
  ref JSX; hole JSX inside conditions; spread-child JSX; JSX after siblings that need ids);
- fragment branches of conditions and `<Show>` with a static text body inside a native
  element (§7);
- the `children` attribute in all positions, spreads included;
- removed 1.x forms, `_hk`, `$key`, duplicated attributes, a textarea `value`, events with
  member values;
- `effectWrapper` off and named, `memoWrapper` off and named, `wrapConditionals` off,
  `staticMarker`;
- a dropped component ref;
- arrow and block class fields with JSX;
- a TS-wrapped declarator beside a bare one;
- `this` as a nested root's tag inside a function;
- dynamic mode: a DOM element inside a universal component child, a universal element
  inside a DOM component child, both nesting errors, `hydratable` and `dev` with a `dom`
  renderer, `_$delegateEvents` together with universal helpers.

Also add `jsx/universal/*` option tasks (at least effect-wrapper-off, memo-wrapper-off,
no-wrap-conditionals, static-marker, built-ins) to `tasks.rs`, and `universal`/`dynamic`
static-value checks to `--facts` (§6).

## 12. Decisions (as built)

- **Crate (§9.4):** option 1. Universal output is `solid_emit_dom::universal`, behind
  `DomEmitter::universal`, sharing `Lowering`, `Sources`, the shapes and the `jsx` pass's DOM
  splicer. The DOM-only options are off in the shared options (`UniversalOptions::shared`); the
  helper ranks and the built-in rank come from the emitter (`DomEmitter::helper_rank`).
- **Traversal (§2.3):** `Mode::Universal`; `Lower::lower` takes `inline: &mut dyn Inline<Self>`,
  and the traversal's `State` no longer owns the emitter (every walk takes it as a parameter).
  The fast path for modules without nested roots passes an `Inline` that has nothing to walk. The
  TS-wrapped declarator beside a bare one is the plan fact `Plans::wrapped_beside_bare`, refused
  by `traverse` in universal mode (the fast path included).
- **Plan extensions (§9.2):** under `PlanOptions::universal`, the removed 1.x forms and `_hk` are
  planned as ordinary attributes (`Element::removed` still names the first removed form). Always:
  `AttrSlot::Event::dynamic`, `AttrSlot::Inline::text_span` (a string's literal span, for source
  maps), `ComponentRef::Dropped` (the DOM and SSR skip it like a ref without an expression).
- **§7, the lowered branches:** a child hole's condition reads its branches as lowered under
  `PlanOptions::universal`: an element or component dynamic, a fragment by its value (0 children
  static, 1 its child, more an array dynamic if a child is and no marker precedes the fragment); a
  fragment's dynamic expression or spread child is a `memo` call (dynamic) or, without a memo
  helper (`PlanOptions::memo_wrapper`), a thunk or a plain callee (static). Refused: a fragment
  deeper inside a branch under anything but a condition, a logical expression, an array or a
  sequence, JSX inside a fragment's child, another kind of callee without a memo helper. The probe `universal-conditions-fragments.tsx` confirms §7 (unmemoized in universal,
  memoized in the DOM).
- **Quirks found while porting:** a component ref written without an expression (`ref`,
  `ref="x"`) also names a `_ref$` and imports `applyRef` in universal; a class property's root is
  an arrow called in place spanned like the element (the DOM spans it like the property).
- **Harness:** `jsx/universal/*` variants for `effectWrapper` (off, named), `memoWrapper` (off,
  named), `wrapConditionals` off, `staticMarker`, `builtIns`, `lowerShow` off. `--facts` checks
  static values in universal and dynamic (`StatementEnd`) and answers universal's folded
  attribute values; a read inside a function in JSX is binding collection, not the transform's.
  `--coverage --why` lists `jsx/universal`.
- **A DOM fix the probes found:** the DOM splicer never walked the declarators it split off
  before a root's setup, so a TS-wrapped root among them stayed raw (`universal-declarators.tsx`).
- **Slices 1–2 (as built):** native roots with static attributes as written, text runs merged
  with folded expressions (decoded, unescaped), a `_el$` for each run when the element has
  several children (the plan's child count is legacy's `significant`), nested elements flattened
  into the root's declarations and calls, component and fragment children, and holes (raw,
  thunk, callee, conditions with a hoisted `_c$`) with their anchors. A fragment in a hole is a
  nested root, so the §7 rule reaches compiled output only with inline nested roots (slice 7);
  `--facts` counts a question about a node holding a fragment in a native element's hole as a
  rewritten node.
- **Slices 3–5 (as built):** the effect (one per root, slots in subtree order, a called
  function's own function as a lone slot's getter, `effectWrapper` off making every attribute
  static), element refs through the DOM's `RefCall` and `ref_statements` (the protocol and its
  TS unwrapping are the same; groups in reverse order, after the `insertNode`s), and spreads.
  The plan carries what the spread path reads beyond the DOM's: a prop's literal span, its
  in-place fold and its inline condition (`SpreadValue::Expression::{fold, condition,
  container, called_function}`, the fold and condition under `PlanOptions::universal`).
  Refused: a `children` attribute (both paths), a `<Show>` hole.
- **Slice 6 (as built):** `universal::shape` describes a native root's output to the traversal:
  each declaration's props, each call (refs and holes as the DOM's shapes, `setProp` values,
  spread sources by form, running objects with a getter's condition memoized inline, components
  and fragments in place), then the effect's getter (a lone called function's callee, one slot
  concise, several a block). The deferred positions need nothing else. `Lowering` reaches the
  module's state through the `RootLowering` it lays out for (`Lowering::cx`), and holds the
  traversal's `Inline` hook for a root that holds other roots. The positions legacy walks inline
  (a static attribute's value, a ref, a hole, a spread child) are refused when they hold a nested
  root, until slice 7. A spread element's refs take their place among its spread entries in
  source order.
- **Slice 7 (as built):** the inline positions call `Inline::walk` at legacy's point (a static
  attribute's value, including a handler and every value with `effectWrapper` off, and a static
  `setProp` before a spread, as the attribute is reached; a ref before its `_ref$`; a hole before
  its `_c$`; a spread child). The traversal resolves the expression against the root's containers
  (cached per root; a `<Show>` body's are its parent's) and runs the transform walk with its live
  state; a root lowered there does not take or place the `this` capture (`State::inline`), its
  parent does. Two findings: a dynamic hole whose value is a root with setup is the arrow that
  root lowered to (`Shape::LoweredCallee`: the lowered value is a zero-argument call, which
  Babel unwraps; only the spans differ from a thunk), and a spread getter returning a root
  hoists the root's setup into the getter. Refused: a nested root whose own tag spells `this`
  (§1 item 4; the plan does not know which roots legacy lowers inline).
- **Slice 8 (as built):** a `<Show>` hole of a native element walks `when`, lowers the consequent
  (`RootKey::ShowBody` or `ShowCallbackBody`) through `Inline::root` (the traversal's
  `lower_key` with the parent's containers, in place), then walks `fallback`, before any `_c$`.
  Its condition reads the branches as lowered (§7 kind 3, confirmed by `universal-show.tsx`: a
  static-text body is not memoized): the consequent is the children's lowered fragment value
  (a callback's element body a call, its fragment body by the same rule), the fallback any
  lowered branch, a condition in the fallback decided the same way. A `<Show>` elsewhere (a
  fragment's or a component's child) stays raw for the deferred walk and keeps the DOM's rule.
  Fixed on the way: the check for a root whose value is a root as written unwrapped one-item
  sequences in every mode, which refused a universal `<Show>` body whose one element is a bare
  `createElement` call holding a nested root; only SSR writes such a wrapper.
- **Slice 9 (as built):** `this` captures and class properties were already the DOM's with
  `Mode::Universal`'s class-property walk (slice 0); the universal-only case is §1 item 4. The
  plan records the `this` of a nested root's own tag when the root owns its `this`
  (`Plans::this_tags`); the traversal captures it only when it lowers that root during an inline
  walk (the capture's usual allocation and placement; `EmitOrder::captured_tags`), and the
  builder writes the capture's name for `Callee::This` then, spanned like the `this`. In a
  deferred position the tag stays `this`, as in the DOM. A `<Show>` callback body with its own
  `this` tag is still refused (it is lowered inline through `Inline::root`, and the plan does not
  model its capture). The probe also confirmed a legacy quirk the rebuild now matches: inside a
  function in the inline root's parent, the nested root reuses the parent's capture name. Fixed
  in the DOM splicer on the way (`dom-this-function-top-statement.tsx`): a function-top capture
  in a statement root's value was inserted twice.
- **The small refusals (as built):**
  - The `children` attribute (§3): without a spread the plan promotes the last one under the
    universal rules (no `textContent` reset, no void-element rule, an empty container clears
    it, a string decoded); with a spread it promotes the last one before the first spread that
    reads nothing reactive (legacy's `lower_universal_attribute` records it, never a `setProp`).
    The emitter never writes the slot, and the spread's `hasChildren` reads the JSX children
    only. A later or dynamic one with a spread is a running prop, as before.
  - Fragments in condition branches (§7): a fragment child holding JSX is raw for the deferred
    walk, so its lowered value is its source (with tags) when static and the `memo` call when
    dynamic. Still refused: a dynamic one without a memo helper. A fragment deeper inside a
    branch (`a ? (b ? <>x</> : null) : null`, `[<>x</>]`) is matched since: legacy reads its
    lowered value with no marker, its one child's included (a marked child left raw counts as
    written), beside the branch's own reads; one under any other expression stays refused.
  - The TS-wrapped declarator beside a bare one (§1 item 3, now verified): the traversal's
    universal mode skips it in the transform walk; the statement's deferred walk lowers it
    after the bare ones, or the list's when it was split off before a bare root's setup. The
    plan fact keeps such a module off the fast path.
- **Host routing:** `generate: "universal"` goes through the rebuild under
  `SOLID_COMPILER_PIPELINE=new|both` (`src/rebuilt.rs`, since slice 0), with legacy as the
  fallback (and the default until the cutover, which made the rebuild the default);
  `dynamic` goes the same way since slice 10. Under `both` with
  `SOLID_CORPUS_BOTH=1`, the corpus ledger holds (0 moved; `jsx/universal` 3541 of 3542 calls
  rebuilt, the other a `<Show>` callback limit the DOM shares) and so does the vitest suite.
- **Fuzzing (universal and dynamic tasks added to the gate):** two findings, both matched
  (`universal-fuzz-findings.tsx`). A condition's test holding an element is read as lowered
  (`Builder::test_dynamic` under `Branches::Lowered`: an element outside functions is a call, so
  the test memoizes; a fragment there is refused). A root lowered inline is plain code when the
  transform walk of an enclosing generated function (a component's children getter) passes over
  it later: legacy's walk processes the getters in it then, so its deferred roots lower before a
  sibling's; the traversal now walks a root's output whenever it meets a root lowered earlier.
  A longer pass found two more: an element branch under a static marker is static as lowered
  (the marker stays on the call), and a static attribute before a spread that folds to a literal
  is walked as folded (the JSX it held is dropped, which the traversal refuses, as in the DOM).
- **Slice 10, dynamic mode (as built):** probes first (`dynamic-*.tsx`, one per routing case
  of §8), then routing. Without a renderer named `"dom"`, the host compiles `dynamic` as
  universal output. With one, `Generate::Dynamic` (`DynamicOptions`: the DOM renderer's
  `DomOptions`, its module the renderer's `moduleName` or the top one, source names off; the top
  module; the renderer's tags) drives `DomEmitter::dynamic` under `Mode::Universal`, one lowering
  state for both layouts. Dev output without hydration is refused (`dynamic option`);
  hydratable output is ported.
  - The plan routes each native element by its tag as written (`PlanOptions::dom_elements`,
    `PlanOptions::universal_tag`) and plans it as its renderer reads it (`Element::universal`:
    the attribute rules, `children`, folds, and a hole's branches as lowered or as written all
    follow the element's renderer, not the module's). Under a DOM element, a component's or a
    fragment's universal element child is `PlanNode::Foreign`: a root of its own
    (`RootKey::Jsx`, nested in its parent, `Plans::foreign`), so the traversal numbers it where
    legacy's deferred walk meets it. The emitter lays it out as `NodeLayout::Root` (the shape's
    `Out::Root`, built from the parent's expressions where the parent's output holds it; the
    splicer's nested spans recurse into it as into a `<Show>` body).
  - `Lowering::universal` is the renderer of the element the components and fragments being
    laid out sit in: a template root starts a DOM context, a universal root (or a root that is a
    component or fragment) a universal one. It picks the component ref protocol (the dropped
    ref's `_ref$`), the fragment array span and the helper imports.
  - Imports (`DomEmitter::helper_import`): the universal renderer's own helpers rank first, in
    universal order, from the top module as `_$name2` (`NativeLayout::suffix` for the
    builders); everything else ranks in the DOM's order after them, the wrappers (`memo`,
    `effect`, `createComponent`, `mergeProps`, `applyRef`, `setProperty`,
    `setStatefulProperty`) from the top module and the rest from the DOM renderer's. Built-ins
    come last, the DOM layouts' first: legacy appends the universal transform's own to the DOM
    transform's list, so `Imports::request` moves an import requested again at a lower rank.
  - The nesting errors are the emitter's: a universal child in a DOM element (its children and
    its static subtrees, six spaces) and a DOM child in a universal element (eight), in legacy's
    order (the DOM root checks its subtree's removed attributes first, skipping universal
    elements).
  - Errors after errors (found by the fuzz pass, then in the DOM too): legacy records an error
    and goes on in two places, and the last recorded error is the one it reports. Its universal
    transform records a root lowered inline that failed and goes on laying out the parent, whose
    own later error replaces it, while its walk does nothing more (`RootLowering::recorded`:
    later inline walks are skipped). Its DOM and universal transforms lower a declaration's later
    bare roots after one failed, and its DOM transform every class property's root
    (`State::lower_after_error`, their inline walks inert; `Plans::lowered_after_error` keeps
    such a module off the traversal's fast path). A refusal stays one.
  - Coverage: `jsx/dynamic` 97.5% of the inputs, every module compiled the same as legacy
    (`DOM_ELEMENTS` reach universal elements in 39 files and the nesting errors in 86). New
    `solid_diff` tasks: `jsx/dynamic/source-map`, `jsx/dynamic/renderer-module-default` (DOM
    helpers from the top module) and `jsx/dynamic/no-dom-renderer` (universal output).
