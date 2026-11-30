# Legacy JSX → DOM transform: inventory for the render plan

> **Archived.** This inventory describes `crates/solid_legacy`, which was deleted on `rebuild-22-legacy-deleted` (`docs/legacy-removal.md`); the paths and line numbers it cites no longer exist. It still explains why the rebuild does what it does.

> **Batch 5:** the rebuild no longer reproduces legacy's root order (the finding below). Roots are
> laid out in source order and named in that order; outputs differ from legacy's by numbering
> only (`solid-diff --canonical`). See `DESIGN.md` **Order**.

What the legacy DOM transform decides, in what order, and what shapes its output text. The
rebuilt plan and DOM emitter must reproduce all of it byte for byte. Every `file:line` is
relative to `crates/solid_legacy/src/` at commit `bc9f0152f`. Read it with `DESIGN.md`.

## The one finding that shapes the design

Every generated name (`_el$N`, `_tmpl$N`, `_c$`, `_ref$`, `_o$`), the built-in import order
and the delegated-event order follow **the order legacy lowers roots in: top-down, outer root
first, nested roots after**, in each mode's own output order. Emitting bottom-up would renumber
everything. The plan is therefore emitted top-down in a precomputed `EmitOrder`, with nested
roots left as placeholders, and spliced afterwards.

## 1. Pipeline order

`compile_inner` (compiler.rs:302-334) → `compile_lowered` (338-492):

1. `require_import_source` gate (348-361): returns the authored text.
2. TSRX `clear_generated_spans` (363-366).
3. Pre-pass `anchor_coverage_pragmas` (368 → component_children.rs:358-411): re-anchors
   `{/* c8 ignore */}` comments and fills a thread-local map that the children getters read
   (component_children.rs:83-84, 171-173).
4. Pre-pass `lower_show` (370-378), gated on `lower_show && wrap_conditionals && memo_wrapper !=
Disabled`, in every mode. It builds its own scoping (lower_show.rs:44-47), collects
   import/accessor/store facts (77-172), then rewrites `<Show>` into
   `{when ? <>children</> : fallback}` (Form::Container, 282-284) or `<>{…}</>` (Form::Fragment,
   285-294; 766-788). A callback child gets copies of `when` substituted (476-497, 690-708).
5. The mode transform (381-395), then `prepend_helpers` with `validate` (393-394); SSR also
   `hoist_props` (450). Then codegen (470-481).

Inside the transform (`shared/transform.rs`):

- `visit_program` (366-369): `scan_taken_names` (bindings.rs:291-328: every binding or reference
  name taken, assignment targets marked reassigned, then `scan_module_constants` 238-271), then
  `scan_builtin_shadowing` (bindings.rs:336-351), then `process_statements(program.body)`.
- `process_statements` (statements.rs:44-107), for every statement list: a var-init JSX root
  (55-72) and a return JSX root (74-85) hoist their setup before the statement (splitting earlier
  declarators, 180-191); any other statement lowers expression-position roots through
  `visit_expression` (transform.rs:378-409). Each statement is followed by a statement-level
  deferred pass, and the list ends with a container-end deferred pass over the new body (103).
- Expression roots: `replace_this_in_jsx_root` (389), then lowering; the replacement is not
  re-walked (396, 404): raw JSX left inside it waits for a deferred pass.
- Functions open a binding frame, declare params, and on exit place a `this` capture made inside
  (144-159) and `mark_body_lowered` (182, 211).
- Per root: `check_removed_attributes_in_subtree` (element.rs:285, 230-247 → removed.rs).

### Deferred lowering

Babel replaces a root in place and its queue later visits raw JSX the element transforms left
inside the replacement (attribute values, holes, getters, handlers, refs); JSX in setup
statements inserted before the statement is visited after the whole container. Legacy mimics
this with `DeferredJsxLowerer` (transform.rs:426-476), which walks the **lowered output** and
lowers raw JSX it meets. `mark_body_lowered`/`is_body_lowered` (34-40, 599-607) skip bodies
already processed (keyed by node address, since synthesized nodes share spans);
`body_lowering_settled` (47-49) is true for DOM and universal and `jsx_root_span.is_none()` for
SSR; the IIFE-callee tracking (240-254) is a no-op for DOM. None of this produces DOM output of
its own; it fixes the order nested roots are lowered in, and so their numbers (§2.6).

## 2. Output-shaping state

### 2.1 Generated names

`next_unique_local` (utils.rs:680-692) increments and skips names in `taken_names`;
`indexed_local` gives `_p$` for 1, `_p$N` for N ≥ 2 (670-676). All counters are per file and
never reset (element.rs:201-205).

| Name                           | Counter                           | Allocated at                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ------------------------------ | --------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `_el$N`                        | `element_index` (ids.rs:5-7)      | every native template root, used or not (element.rs:328, before attributes); dynamic `textContent` text node (attrs.rs:391); text, static-expression and static-element walks when `detect_expressions` fires (children.rs:131, 205, 259); shared `<!>` marker (291), dedicated `<!>` (804), hydration `<!$>` start/marker/current (745, 749, 750); `claim_following_walk` **pre-allocates the next sibling's id** (913-914, consumed at 125, 198, 253, 979-982); dynamic native child (979-982). Pruned walks (element.rs:434, 714-748) keep their numbers, so gaps occur. |
| `_tmpl$N`                      | `template_index` (template.rs:51) | at the end of each native template root, after its children (element.rs:427-431 → template.rs:325-355); 0-based: `_tmpl$`, `_tmpl$2`, … (utils.rs:694-715)                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `_ref$N`                       | `ref_index` (ids.rs:9-11)         | element refs that are not const/function/array (attrs.rs:483); component call and assignable refs (refs.rs:78, 103)                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `_c$N`                         | `condition_index` (ids.rs:13-15)  | only the hoisted condition of a native child insert (condition.rs:227 via dom/condition.rs:80-83)                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `_o$N`                         | `owner_index` (ids.rs:19-21)      | end of a template root when it has claims (element.rs:395-399)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `_self$N`                      | `this_index` (this.rs:34-36)      | first `this` of the root's pre-pass, before any `_el$` of that root; shared by all roots of a function until placed (this.rs:7-17, 30-32)                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `_v$`, `_$p`, `_p$`, `r$`, `e` | fixed                             | dynamics.rs:145-166, 262, 325; refs.rs:54, 97; events.rs:256; multi-binding keys `get_numbered_id(i)` (utils.rs:634-668)                                                                                                                                                                                                                                                                                                                                                                                                                                                    |

### 2.2 Templates

Deduplicated on the emitted HTML alone; the first registration keeps its name, flag and span
(template.rs:332-341). Declared in registration order (311-313), each `/*#__PURE__*/` (657).
`validate` checks `closed_html` in registration order; the first malformed template is the error
(295-310).

### 2.3 Imports

Helper order is fixed by code, not use (template.rs:178-277): template, getNextElement,
getNextMarker, getNextMatch, getFirstChild, getNextSibling, getOwner, insert, scope, memo,
createComponent, spread, mergeProps, applyRef, ref, style, setStyleProperty, readShallow,
className, effect, setAttribute, setAttributeNS, claimElement, setProperty,
setStatefulProperty, heldRead, addEvent, strictHandler, delegateEvents, runHydrationEvents.
Wrapper helpers import from `wrapper_module_name` or `module_name` (637-643). Built-ins follow,
in first-use order (278-282; registered in component.rs:323-332). Then templates, the body, and
`_$delegateEvents([...])` appended at the end of the file (315-318).

### 2.4 Delegated events

First-registration order, deduplicated (events.rs:166-178), registered while attributes lower.

### 2.5 Declarations

- Template root setup: `var _el$ = tmpl()` (or `getNextElement`), declarations (walks, text
  node, `_o$`), operations, `runHydrationEvents()` (element.rs:442-461); in expression position
  wrapped in an arrow IIFE (249-260).
- Operations per element (attrs.rs:210-256, element.rs:362-402): events **unshifted, last event
  first** (243-245); static attribute and `prop:` writes in plan order; refs (246-248);
  `claimElement` when the element has no dynamics (249-255); custom-element `_$owner` (362-367);
  child operations in order; **one `effect` for the whole root, last** (400-402). With a spread:
  `spread(...)` first, then refs (184-192).
- Statement roots: setup before the statement in the same block (statements.rs:68-70, 82-84).
- Class field: IIFE, or capture IIFE around setup IIFE (350-372); arrow fields get a block body.
- Component `_ref$` setup lives in the component's IIFE (component.rs:140-143).
- Condition: `(() => { var _c$ = memo(...); return () => ...; })()` (condition.rs:45-60).

### 2.6 Traversal order behind the text

1. Statements in container order; nested statement lists are fully processed when reached.
2. Within a root, the inline tree lowers recursively (native descendants, component children
   that are elements/fragments, fragment children). Component children lower before the parent's
   marker for that child (children.rs:163 then 164), so their numbers fall between the parent's.
   Templates register in post-order.
3. Raw JSX in the replacement (prop getters, IIFE bodies) is lowered by the statement deferred
   pass, top-down in **output order**: events (reversed), static writes, refs, child inserts,
   then the effect with the dynamic attribute values; each recursively.
4. Raw JSX in setup statements of var-init/return roots lowers at the container end.

So the order depends on each mode's output layout, and nested roots always number after their
containing root.

## 3. Constructs

### 3.1 Elements

- Tag routing: uppercase / `_` / `$` initial, member or `this` → component (utils.rs:41-54);
  foreign elements in dynamic mode stay raw (element.rs:213-224, 268-276); a fragment child of a
  native element is an error (children.rs:411-415).
- Normalization before classification: a native `children` attribute becomes the child when the
  element has no children, no spread and isn't void; a later `textContent` resets it
  (element.rs:299-315, 646-704; children.rs:955-975); textarea `value` folds into children
  (attr_plan.rs:481-490).
- `attr_plan::plan_attributes` (attr_plan.rs:326-428): drops `_hk`; `$key` stripped (SSR:
  `_key`); `xmlns` dropped on wrapped or svg/math roots (367-369; element.rs:321-344); empty
  containers dropped; `fold_confident` (391; 273-310) using `evaluate_confident` (113-268:
  strings, numbers, booleans, nullish, objects, `&& || ?? ?: ! - void typeof + - * /`);
  `special_case_stateful_plans` (436-503: literal `value`/`checked`/`muted`… → attribute, else
  `prop:x`); `dedupe_plans` last wins except `ref` (1003-1013). DOM only:
  `wrap_styles_for_no_inline` (528-551), `merge_static_styles` (one static `style` appended last,
  594-696), `split_style_object` → `style:k` (701-766), `split_class_array` (771-836),
  `split_class_list` → `class:k` (841-915), `combine_class_attributes` → template literal with
  `|| ""` (920-997).
- Disposition (`classify_plan`, attrs.rs:265-328): Skip (`$ServerOnly` when hydratable,
  `children`, `={false}`), Inline (valueless, literal, `={true}`), Runtime (reserved `style:`
  `class:` `prop:`, child properties `innerHTML textContent innerText children`, `select.value`,
  the rest).
- Runtime (`lower_runtime_attribute`, 334-430):
  - ref (434-529): const identifier/function/array → `_$ref(() => v, el)`; otherwise
    `var _ref$ = v;` then `typeof … || Array.isArray(…) ? _$ref(...) : v = el` for lvalues,
    `&&` otherwise; TS `!`/`as` unwrapped (441-451).
  - events (`onX`, events.rs:12-113): delegated when `delegate_events && (built-in list ||
delegated_events)` (157-164) → `el.$$click = h`, `el.$$clickData = d`, or
    `_$addEvent(el, "click", h, true)`; otherwise `addEventListener`, `e => h(d, e)` or
    `_$addEvent`. Resolvable handler test (239-247) uses `bindings.is_function` (order-sensitive,
    §5). Dev wraps with `strictHandler` (120-155).
  - dynamic when `effect_wrapper.is_some() && !marker_static && (is_dynamic(raw) || (class|style
&& !confident))` (374-378) → effect batch (399-409); else immediate write (413-428).
- `set_attr_expression` (set*attr.rs:28-250): `setStyleProperty` (unwraps `x = v`, 56-80);
  `classList.toggle(name, !!v)` (82-102); `*$style(el, v[, prev])` (104-111); `_$className`(113-120); textContent`.data =`or hydratable`setProperty(el, "data", v)`(122-137); child,`prop:`and locked properties (139-218:`setProperty`for hydratable locked,`select.value`,
checkable input value; else `el.p = v`; `?? ""`for input/textarea values 176-193; dev
stateful →`setStatefulProperty`199-216);`setAttributeNS`for known namespaces (220-237);`setAttribute` (239-249).
- Effect batch (dynamics.rs:87-335): one slot → `effect(() => v, (_v$[, _$p]) => set)` with a
  zero-arg IIFE unwrapped to its callee (433-450); several → `effect(() => ({e, t, …}), ({e, t},
_p$) => { e !== _p$?.e && set; … })`; textContent compares `!_p$ || …` (257-280); stateful
  properties get the `heldRead` guard (227-252, 315-320); `readShallow` on non-literal
  class/style (47-77); `!!` for class toggles (132-140, 194-202); claims at the tail with `_o$`
  (99-102, 321); `sourceNames.bindings` labels (112-125).
- Namespaces: template-root SVG/MathML other than `<svg>`/`<math>` (tag list or `xmlns`) wraps
  as `<svg>…</svg>` with template flag 2 (element.rs:409-415, 597-613); flag 1 (`importNode`)
  for subtrees with a custom element, `is=`, or `img`/`iframe` with `loading` (416-418, 503-523).
- Custom elements: `el._$owner = _$getOwner()` when `context_to_custom_elements`
  (element.rs:479-490, 525-546); also forces the dynamic child path (static_template.rs:32-34)
  and `detect_expressions` (children.rs:501-513).
- Claim targets `a[href]`, `form[action]` (element.rs:555-579; attrs.rs:249-255); never inlined
  statically (static_template.rs:26-28).
- `textContent`/`innerHTML`: always runtime; a dynamic `textContent` adds a `' '` placeholder and
  a `firstChild` text node id, only without children (element.rs:371-377; attrs.rs:387-395);
  with JSX children it is dropped (attrs.rs:214-216).
- Removed 1.x forms (`classList`, `on:`, `oncapture:`, `attr:`, `bool:`, `use:`): errors on
  native elements, in document order over the root's native subtree (removed.rs:18-77).
- Hydratable skip-template for `$ServerOnly` and `html`/`head`/`body` → `getNextElement()`
  without a template (element.rs:424-431).
- Closing-tag omission (attrs.rs:588-655, children.rs:431-461); the `closed` variant always closes
  (element.rs:403-408); `noscript` children skipped (378); `<pre>`/`<listing>` drop a leading
  newline (children.rs:596-623).
- Static fast path: `lower_static_native_template` (static_template.rs:11-135) inlines a subtree
  with no ids.

### 3.2 Children of native elements (children.rs:55-421)

- Filtered children (89-99); text `trim_jsx_text` + `escape_html_text`; static expressions via
  `static_jsx_expression_value` with bindings then `escape_html_text_expression` (250-251);
  adjacent text merges (108).
- Walk ids only when `detect_expressions` fires (469-594) or the id was pre-claimed.
- Dynamic holes (`is_dynamic_child_slot`, check*tags false, 323) → `dom_child_expression`
  (dom/condition.rs:75-88): hoisted condition, zero-arg call reduced to its callee, or `() => v`;
  hydratable holes that can allocate ids get `*$scope(...)`(340-348, 1049-1072);`insert(el, v[, marker[, initial]][, label])` (template.rs:366-389).
- Markers (`dynamic_slot_marker`, 651-723): hydratable `<!$><!/>` with `getNextMarker`
  (726-770); two or more slots → next sibling id or a dedicated `<!>` (773-810); boxed by text →
  `<!>` (693-704); otherwise the claimed next sibling id, `null` when `check_length`, or none. A
  single slot boxed by text shares a `<!>` (285-304).
- Component child → `insert(el, createComponent(...), marker)` without thunk or label
  (161-183). Spread child `{...x}` → `() => x` when dynamic (1111-1125).
- Walks chain `firstChild.nextSibling…` from the last walk or hydration anchor
  (template.rs:532-556); dev + hydratable uses `getFirstChild`/`getNextSibling`
  (children.rs:1074-1108); hydratable `<html>` uses `getNextMatch` (920-936).
- `wrapConditionals` (`transform_condition`, condition.rs:137-161, 238-370): memoize the test
  only when a branch is dynamic (check_tags true) and the test is dynamic (false); no `!!` for
  boolean expressions (100-127); `a && b` → `_c$() ? b : a` or `_c$() && b` (342-368); walks the
  left spine of `||`/`??` (318-333); branches recurse inline (293-303); registers the memo import
  on entry even when nothing changes (247-249).

### 3.3 Fragments and expression roots (shared/fragment.rs:14-80)

Text → string literals with entities decoded; dynamic container → `memo(thunk)`
(`dynamic_child_thunk`, mode_lower.rs:48-62); element → its IIFE or template call; spread →
`memo(() => x)`. Zero children → `[]`, one → the value, more → an array whose span in DOM is the
first child's (dom/condition.rs:63-68).

### 3.4 Components (shared/component.rs:68-207)

- Callee (component*callee.rs:26-128): unshadowed built-in → `*$Name` plus import; member tags
  kept, non-identifier keys computed (89-113); `this` raw only as the root tag, else `_self$`;
generated identifiers get `Span::new(0, 0)` (69, 127).
- Props in source order: spreads flush the running object, a dynamic spread → `() => x` and
  forces `mergeProps` (component_props.rs:85-141); valueless → `true`; strings decoded;
  containers dynamic by `is_dynamic(check_tags = true)` (262-277) → condition shapes inlined with
  `memo(() => t)()` (127-131), else a getter, inlining a user zero-arg IIFE body (147-156).
- `ref` (refs.rs:36-126): const/function/array pass through; a call → `var _ref$ = c` plus
  `ref(r$) { typeof … && applyRef(_ref$, r$) }`; an lvalue → `ref(r$) { var _ref$ = v; … ?
applyRef : v = r$ }`.
- Children (component_children.rs:76-218): text → strings; expressions dynamic by check_tags
  true, condition shapes inlined; JSX elements and fragments lowered inline with setup kept apart
  (a zero-arg IIFE fragment is split, 162); one child → a getter unless static, its setup inside
  the getter; several → an array (elements as their IIFE, dynamic expressions as `memo(() =>
…)`); the getter's span is the coverage-pragma span (171-173).
- Props object: `{}`, the single object, or `mergeProps(...)` (component_props.rs:101-115).
- `sourceNames.components`: the tag text as written, `this` when the source reads `this`
  (component.rs:191-202, 292-294), plus the location.
- Built-ins (`For Show Switch Match Loading Reveal Portal Repeat Dynamic Errored`,
  compiler.rs:102-104) are only aliased and imported in DOM; `Show` also goes through
  `lower_show`. `hoistProps` is SSR only (443-450).

### 3.5 Hydration and dev

Hydration (§3.7 in detail): `getNextElement` (element.rs:465-477), markers and anchors
(children.rs:726-770), no per-slot markers (74), `find_last_element` counts any retained child
(444), `scope()`,
`runHydrationEvents()` once per template root when delegated events or a spread are seen (saved
and restored per root: element.rs:289-290, 432-433, 450-460; events.rs:26-28; spread.rs:33-35),
`setProperty` for locked properties (set_attr.rs:155), skip-template, `$ServerOnly`. Dev:
`strictHandler`, `setStatefulProperty` (compiler.rs:544), validating walks (children.rs:1081-1107),
`lower_show` defaulting to `!dev` on the JS side (compiler.rs:138-141).

### 3.6 Options

| Option                                       | Effect                                                                                                 |
| -------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| hydratable, dev                              | §3.5                                                                                                   |
| source_names.{components,bindings,locations} | component.rs:191-202; dynamics.rs:112-125; template.rs:366-406; spread.rs:139-153; compiler.rs:534-538 |
| context_to_custom_elements                   | element.rs:479-486; children.rs:501                                                                    |
| delegate_events / delegated_events           | events.rs:157-164                                                                                      |
| omit_quotes / omit_attribute_spacing         | attrs.rs:695-729                                                                                       |
| inline_styles                                | attr_plan.rs:414-417; children.rs:539; spread.rs:190                                                   |
| effect_wrapper                               | element.rs:145-147; `None` → no dynamic attributes (attrs.rs:374)                                      |
| wrap_conditionals                            | dom/condition.rs:80; component.rs:127; lower_show gate (compiler.rs:370)                               |
| memo_wrapper                                 | condition.rs:174-203, 247-249; lower_show gate                                                         |
| static_marker                                | classify.rs:62-65; attr_plan.rs:316-318, 389; spread.rs:47-52                                          |
| validate                                     | template.rs:295                                                                                        |
| omit_last/nested_closing_tag(s)              | attrs.rs:588-655                                                                                       |
| built_ins                                    | callee aliasing, shadow scan, lower_show                                                               |
| module_name / renderers                      | imports; dynamic mode (compiler.rs:396-428, 567-595)                                                   |
| require_import_source / lower_show           | compiler.rs:348, 370                                                                                   |

### 3.7 Hydratable output (`hydratable: true`)

Everything above holds, except for these differences. All are output-mode decisions; the plan
only carries three syntactic facts the DOM and SSR transforms share (a `$ServerOnly` attribute,
whether a hole's value can render nodes, whether it is a function as written).

- **Root call** (element.rs:465-477): `_$getNextElement(_tmpl$)` instead of `_tmpl$()`, for
  every native root, in place or with setup. **Adopted roots** (element.rs:421-431): a root with
  a `$ServerOnly` attribute (an identifier name, on the root only) or a root `html`, `head` or
  `body` registers no template (no `_tmpl$` name, no `template` import, no `validate`) and calls
  `_$getNextElement()`; its markup is still built and thrown away.
- **`$ServerOnly`** is skipped like `children` (attrs.rs:266), in the template and in the static
  fast path, which uses the same disposition (attrs.rs:661-692).
- **Hole markers** (children.rs:651-672, 726-770): every slot marker (holes, spread children,
  component children) is a `<!$><!/>` pair when the parent has more than one significant child
  (`checkLength`), else none: `var _el$S = <walk>;` to the start, then
  `var [_el$E, _el$C] = _$getNextMarker(_el$S.nextSibling);` (three `_el$` names in that order),
  and `_$insert(parent, value, _el$E, _el$C)`. Later walks in the parent chain from `_el$E`, two
  positions on. No per-slot markers (74), no shared `<!>` (285), no claimed following walk;
  `null` markers never occur. The `hydration_walk_anchor` (element.rs:72-77, template.rs:540)
  is always shadowed by `last_child_walk`, which is set with it and only grows.
- **Closing tags** (children.rs:423-461): `find_last_element` counts every retained child, so
  only the last child of a parent may omit its closing tag.
- **`_$scope`** (children.rs:334-348, 384-390, 1046-1072): a hole read later (`dynamic`, or a
  function as written) whose value can render nodes (`canChildSlotAllocateIds`,
  utils.rs:716-787: anything but a primitive by shape, through `?:`, `&&`/`||`/`??`, sequences,
  assignments, arrays and TypeScript wrappers) is wrapped in `_$scope(v)` when `v` (after the
  hole's own wrapping) is an arrow or function, or an arrow or function called in place, else in
  `_$scope(() => { return v(); })`; a dynamic spread child in `_$scope(() => { return x; })`.
  Component children (component_children.rs) and fragment children are never scoped.
- **`<html>` children** (children.rs:75-79, 216-243, 918-936): a direct child of `<html>` that is
  not inlined is found with `_$getNextMatch(<prev>.nextSibling, "tag")`, `<prev>` the previous
  child found this way, or `_$getNextMatch(<html>.firstChild, "tag")`; inlined children keep their
  walks and do not move `<prev>`.
- **Dev walks** (children.rs:196-215, 1074-1108): with `dev`, the walk to a child element (inlined
  with a walk, or with its own reference, not under `<html>`) checks its tag: `_$getFirstChild(parent,
  "tag")` at index 0, else `_$getNextSibling(<walk to the node before>, "tag")`. These calls are
  never pruned (element.rs:723-755 only prunes single member reads). Text and marker walks stay
  plain.
- **Replayed events** (element.rs:287-290, 432-460; events.rs:21-28; spread.rs:30-35): a template
  root with a delegated event or a spread anywhere in its own template (not in a component child,
  which is its own root) ends its setup with `_$runHydrationEvents();`, and then always has setup.
- **Properties** (set_attr.rs:122-137, 139-170): a dynamic `textContent` writes
  `_$setProperty(text, "data", v)`; every child property (`innerHTML`, `textContent`,
  `innerText`), locked property (`dom_with_state`) and `prop:` of a locked property is written with
  `_$setProperty(el, name, v)`; only a `prop:` of an unlocked property stays `el.name = v` (so dev
  `setStatefulProperty` never occurs). The effect's `heldRead` guard still follows the property's
  state.

## 4. `this` capture and statement positions

`replace_this_in_jsx_root` (transform.rs:263-314) rewrites `this` in the root (expressions and
nested tag names, 316-364), stopping at non-arrow functions and classes; the root tag is left.
Placement: a class method parent → a statement before the JSX statement (statements.rs:62-67,
76-81, 90-95); a function parent → unshifted at the top of the body on exit (transform.rs:144-159,
177-181, 199-210; arrow expression bodies become blocks, 215-235); no parent →
`(() => { const _self$ = this; return … })()` (89-125); class fields per statements.rs:350-438.

Root shapes by position: expression → IIFE; var-init/return → setup hoisted before the statement
(with declarator split); class field → IIFE; arrow class field → block body.

## 5. What the plan cannot read off the untouched tree directly

1. **Static values depend on position and mode** (bindings.rs:214-232). A binding counts only
   after its statement was collected: in DOM, `const a = "x", b = <p>{a}</p>` inside a function
   does not fold `a`, SSR does. A name with no live binding falls back to `module_constants`
   (238-271), position-blind, so a later inner `const c` reads the module's `c`. `is_function`
   (events) and `is_const` (refs) follow the same rule without the fallback. The static-value
   fact needs a "visible at this reference, in this mode" rule.
2. **Three notions of static**: `static_jsx_expression` with bindings (string or number, no
   top-level `?:`; utils.rs:63-84); the same without bindings (children.rs:1131, 1141, 1154);
   `ConfidentValue` for attributes (attr_plan.rs:60-268).
3. **Show lowering** creates roots with no source node (the ternary, the fragment body,
   `void 0`) and several clones of `when`: plan expression references must support cloning.
4. **Spans of generated code** (`Span::new(0, 0)`, `SPAN`, the element span, the first child's
   span, the pragma span) affect comment placement and source maps.
5. **Error order**: removed-attribute errors in root-lowering order (element.rs:285), first error
   stops the traversal (transform.rs:382-384), `validate` errors in template order after the
   transform (template.rs:295-309). Errors must follow the emit order.

## 6. Shared vs duplicated today

Shared by all modes: `Classify`, `ConditionBuilder`/`transform_condition`,
`ModeLower`/`lower_fragment`, `component_callee`, `component_props` helpers,
`refs::component_ref_property`, `attr_plan` (SSR with `is_ssr`, universal for folding),
`BindingTable`, the traversal and deferred lowerer, utils/constants/removed. DOM and universal
share `lower_component_with_setup` and `component_children`; SSR has its own (ssr/transform.rs:
1140-1345, 1373+). Duplicated three times: `process_statements` (SSR collects bindings _before_
a statement, DOM _after_: ssr/transform.rs:3975 vs statements.rs:69, 89), var-init/return
handling, `this` capture, `lower_class_field_value`. Dynamic mode embeds an `AstDomTransform`
with its own `BindingTable`, fed twice (transform.rs:842-846, 864-866).
