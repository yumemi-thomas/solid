# Legacy JSX → SSR transform: inventory for the render plan

> **Archived.** This inventory describes `crates/solid_legacy`, which was deleted on `rebuild-22-legacy-deleted` (`docs/legacy-removal.md`); the paths and line numbers it cites no longer exist. It still explains why the rebuild does what it does.

This document lists what the legacy SSR transform (`generate: "ssr"`, hydratable or not) decides,
in what order, and what shapes its output text. It also says which parts of the current render
plan the SSR transform can consume, and proposes slices for `solid_emit_ssr`. It is the SSR
counterpart of `docs/legacy-dom-inventory.md`; read it with `DESIGN.md`.

Every legacy `file:line` is relative to `crates/solid_legacy/src/` at commit `19b01ce8a`.
`solid_plan` and `solid_emit_dom` were being edited while this was written, so rebuild code is
cited by type and function name. Line numbers are given only for files that were not changing.
Output examples come from `__tests__/fixtures/ssr*/output.js`.

## The findings that shape the SSR emitter

1. **The same two walks order the roots.** `solid_plan::traverse` and `EmitOrder` carry over, with
   four mode deltas (§2.5). SSR numbers names differently from DOM inside a root, but each
   root's names are still allocated in one `Lower::lower` call. Top-down layout works.
2. **There are no setup IIFEs.** A root's holes are `_v$N` temps. In statement position they become
   one `var` before the statement. Elsewhere they become assignments in a comma sequence, with a
   bare `var` placed where Babel's `Scope.push` would put it (§3.3). That placement depends on the
   output tree (getters, thunks and group arrows the transform generates), not only on the
   source.
3. **`hoistProps` (on by default) is a post-pass over the lowered program** with its own
   `oxc_semantic` (`ssr/props.rs`). It touches almost every SSR module that has components. It
   does not fit "facts once on the untouched tree". Port it first as a post-step on the spliced
   output (§10.1). Built (slice 3b): a walk over the spliced output that answers every binding
   question from the untouched tree's `Scoping` and what the emitter recorded, with no second
   semantic analysis.
4. **Escaping is a recursive rewrite of each hole's value** (`ssr/transform.rs:3408-3586`). It also
   decides the shape of nested roots: a native element in an escape position prints as `_tmpl$N`
   or `_$ssr(...)` with no `_$escape` around it.
5. **SSR learns a binding before its statement.** The static-value fact already has
   `CollectAt::StatementStart` (`solid_semantic/src/bindings.rs:39-47`); nothing else in the fact
   has to change. Plans built from mode-specific facts therefore differ by mode (§8).
6. **The plan's structure carries over.** Roots, nodes, components, fragments, `<Show>`, conditions
   and object values are reusable. Attribute slots and spreads need a few more bits: dynamic with
   tags, the literal as written, `$key`, and where the `children` attribute sits (§9).

## 1. Pipeline order

`compile_lowered` (compiler.rs:338-492). It is the same as DOM up to the mode transform:

1. The `require_import_source` gate returns the authored text (348-361). Then TSRX
   `clear_generated_spans` runs (363-366).
2. `anchor_coverage_pragmas` (368) and `lower_show` (370-378) run in every mode. The `lower_show`
   gate is the same as DOM's: `lower_show && wrap_conditionals && memo_wrapper != Disabled`. The
   `<Show>` ternaries it writes are ordinary expressions to SSR.
3. `Generate::Ssr` (429-451):
   - `AstSsrTransform::new`, which reads hydratable, wrap_conditionals,
     `source_names.components`, `location_base`, memo wrapper, static marker, validate and
     built_ins.
   - `enable_hoist_props` when `hoist_props` is set (443-445).
   - `visit_program`. Any error is returned here; `validate` errors were already raised while
     lowering (see below).
   - `hoist_props(program, dev)` (450 → ssr/props.rs:56-131).
   - `prepend_helpers` (451 → ssr/transform.rs:556-698).
   - Codegen (470-481).

Inside the transform:

- `visit_program` (shared/transform.rs:880-883) first collects `foreign_raw_text_spans`
  (ssr/foreign.rs:139). These are the `<script>`/`<style>` elements in SVG/MathML content, found
  over the whole untouched program. Then `visit_program` (366-369) runs `scan_taken_names` and
  `scan_builtin_shadowing` (749-753), then `process_statements(program.body)`.
- `process_statements` (ssr/transform.rs:3966-4062) is SSR's own copy. It differs from DOM's
  `statements.rs:44-107` in five ways:
  - **`bindings.collect(&statement)` runs before the statement** (3976). DOM runs it after
    (statements.rs:69, 89).
  - Every statement goes through `visit_statement` (3990). There is no special var-init or return
    path. Instead, `record_statement_jsx_spans` (4655-4687, called at 3980) marks bare
    `JSXElement` initializers and `return` arguments, and `finalize_template` routes their
    declarations to `pending_statements` (972-1002). Fragments and components are never statement
    roots.
  - The declarator split before a later root's setup is the same as DOM's (4022-4046).
  - Both deferred passes, after each statement (3997-4005) and over the list at its end
    (4053-4058), run only when `jsx_root_span.is_none()`. `body_lowering_settled` follows that
    (shared/transform.rs:771-773). I found no call path that enters `process_statements` while a
    root is being lowered, so this looks defensive. I am not sure.
  - A class method's `this` capture is placed only when not deferring (4011-4021).
- The SSR `VisitMut` (shared/transform.rs:879-1065) keeps a stack of var scopes (`VarScopeKind`,
  ssr/transform.rs:172-196) for bare `var` hoisting:
  - function and arrow bodies, blocks, static blocks and loops are frames;
  - a switch is a marker frame, and parameters are a transparent frame;
  - IIFE callees are tracked by node address (889-902, 240-254).
- SSR does not change the order of the shared pre-pass (`replace_this_in_jsx_root`, 389), of
  expression lowering (378-409) or of `DeferredJsxLowerer` (426-476).
- `validate` runs inside `finalize_template` (921-945) for each template root as it finishes.
  Templates finish in post-order, so errors come in lowering order. DOM validates after the
  transform, in registration order (DOM inventory §2.2).
- Removed 1.x attributes are checked per element as it is reached (2096, 1598). DOM checks a
  root's whole native subtree up front.

Where SSR diverges from DOM: binding timing, statement roots, `var` placement instead of IIFEs,
class-field arrows (§2.5), the `hoistProps` post-pass, and a prelude layout of its own (§6).

## 2. Names and numbering

### 2.1 Generated names

All counters use `next_unique_local` (utils.rs:680-692), which skips names that are in
`taken_names`. They are per file and never reset. `indexed_local` (670-676) produces `_x$` for
the first name, then `_x$2`, `_x$3`, and so on.

| Name                | Counter, allocation site                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `_tmpl$N`           | `template_index`, through `register_template_parts` (725-740) and `next_unique_template_id` (utils.rs:704-717). Called at the end of each template root (`finalize_template` 947-953), so templates register in **post-order** (a component child's template comes before its parent's), and for static-text children of spread elements (1964-1969). Dedup is on parts **after** ASCII conversion. Raw-text templates (children of a spread `<script>`/`<style>`, 1944-1946) are not converted.                                                    |
| `_v$N`              | `value_index` (839-841) through `hoist_expression` (854-873). Every **child** hole gets one, static or not; an **attribute** hole only when its value is dynamic (with tags, honoring the marker): a static one is passed in place (`_$ssr(_tmpl$, _$ssrAttribute("id", _$escape(x, true)))`). In this order: the hydration key (2161-2165), each attribute hole in plan order, the link-claim hole, the option hole, then child holes (`append_child_hole` 3079-3095). `ssr_nullable_attribute` **also takes a `_v$` from this counter for its arrow parameter** (2473), before the hole's own: `((_v$11) => _v$11 == null ? "" : …)` (fixture `ssr/attributeExpressions`).                                                                            |
| `_ref$N`            | `ref_index` (843). Native refs: `var _ref$N = expr`, no markup (2337-2344). Component refs go through `RefPropertyContext::next_ref_id` (3878) into `shared/refs.rs`. One counter serves both.                                                                                                                                                                                                                                                                                                                                                           |
| `_g$N`              | `group_index` (847), in `group_attribute_closures` (1025-1132) at the end of a top-level template. **Runs are numbered in reverse** (1080, 1104), so the last run gets the lowest number: `var _g$3 = …, _g$2 = …` (fixture `ssr/attributeExpressions`). The grouped closures keep the `_v$` numbers they already took, which leaves gaps.                                                                                                                                                                                                                |
| `_c$N`              | `condition_index` (4151). Only the hoisted memo of a dynamic conditional child hole (`dynamic_child_value` 3061-3077 → shared/condition.rs:137). Component props and children inline their memos and take no name.                                                                                                                                                                                                                                                                                                                                        |
| `_s$N`              | `select_index`: a bound `<select value>` (2106-2155).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `_lv$N`             | `link_value_index` (784-786). One per dynamic link attribute of a link-claim anchor. It is a bare `var` (2376-2395).                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `_lk$N`             | `link_attrs_index`: a static anchor's link-attributes object, deduped by entries (`register_link_attrs` 755-771).                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `_sk$N`             | `skip_index`: a spread element's skip predicate, deduped by key set (`register_skip` 742-753). Its parameter is the fixed name `k` (789-832).                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `_self$N`           | `this_index`, in `capture_this_expression` (3780-3797). It is allocated by the root's pre-pass, before any other name of that root, and shared until placed. Same as DOM.                                                                                                                                                                                                                                                                                                                                                                                         |
| `_m$ _P$ _d$ _pN`   | `hoistProps` (ssr/props.rs:541-575, 730-790). These are separate counters that check the **source's** taken names only. They are allocated in the post-pass's own walk over the output, which visits inner sites first. `_pN` uses Babel's `generateUid("p")` sequence (`_p`, `_p2` … `_p9`, `_p0`, `_p1`, `_p10` …).                                                                                                                                                                                                                                                         |
| `r$`                | The fixed name of the component ref method parameter (shared/refs.rs).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |

### 2.2 Allocation order inside one root

For a native template root, `lower_element_impl` (879-906) runs these steps:

1. `_self$`, from the pre-pass.
2. `ssr_template` (2090-2236), pre-order:
   1. `_s$`.
   2. The hydration-key `_v$`.
   3. For each attribute: its `_ref$`, its `_lv$`, the nullable-parameter `_v$`, then the hole's
      `_v$`.
   4. The link and option `_v$`s.
   5. The children, in order. A nested native element recurses into these same steps. A
      component child is lowered whole, with all its names and templates, **before** the parent
      allocates its hole `_v$` (2867-2876). A conditional hole's `_c$` comes before its `_v$`.
3. `_g$`, with the runs reversed.
4. `_tmpl$`. A `_lk$` was registered during step 2 (2205), and a spread child's `_sk$` during
   step 2.5.

Component roots go through the callee (built-in import first), then each prop in source order
(`_ref$`), then each child (lowered inline). Fragment roots go through their children in order
(shared/fragment.rs).

### 2.3 Can DOM's top-down `EmitOrder` replay be used?

Yes. Every name above is allocated while one root is being lowered, apart from the `hoistProps`
names, which come after everything else. Nested roots always lower after their parent, through
the same transform walk and deferred walk as DOM (§2.5). The emitter has to mirror SSR's output
order in its `Shape`. The traverse has to accept the deltas listed in §2.5.

### 2.4 Templates, skips, link objects

The registries are deduplicated on content. The first registration keeps its name. Entries are
declared in registration order (§6).

### 2.5 Traversal deltas from DOM

These are what `solid_plan::traverse` must do differently for SSR:

1. **The in-place form is not an IIFE.** For a root lowered in an expression,
   `Shape::in_place` (order.rs:124-133) wraps the setup into a generated function. SSR's form is
   `(_v$ = init, …, _$ssr(_tmpl$, _v$))`, with no function, and the bare `var` goes elsewhere. The
   emitter needs to know the placement (`Placement`, order.rs:287) when it builds a shape.
2. **Statement roots are only bare `JSXElement` initializers and `return` arguments, and only
   when the template has declarations** (finalize_template 972). This holds whenever the root is
   hydratable, has a hole or a `ref`, or is a `<select value>`. A fragment, a component, or an
   element with no holes has no setup. The traverse still lowers those roots `Hoisted`; an SSR
   `Lower` that returns an empty `setup` for them keeps the order right.
3. **A generated `var` with direct JSX lowers in place.** A child `{<b/>}` is not dynamic (tags do
   not count for child holes), so its hoisted declaration is `var _v$ = <b/>`. The container-end
   pass lowers it in place: `_tmpl$8` in fixture `ssr/jsxAttributeValues`. The traverse refuses
   this today ("JSX in a generated declaration", order.rs:928).
4. **Class property arrows lower eagerly.** SSR's `lower_class_field_value` (4064-4130) visits
   **any** expression body of a class property arrow at the field. It pushes an `Arrow` frame and
   a `Collector` var scope, and builds the body as `{ const _self$ = this; var …; return expr; }`.
   It does so for **every** such arrow, JSX or not, whenever the module is compiled:
   `class A { f = () => 1 }` prints `f = () => { return 1; };`. Its parameters are not visited
   there; the deferred walk after the class reaches them, since the arrow is never marked
   processed. DOM lowers only an element body there and leaves the rest to the deferred walk
   after the class (statements.rs:339-438; `traverse::class_field`,
   `Plans::deferred_class_arrows`). A block-bodied class property arrow is visited at the field
   by the DOM (the generic `value =>` arm), but **not** by SSR, whose deferred walk after the
   class lowers it (`Plans::block_class_arrows`).

The order inside the replacement also needs care. The deferred walk sees declarations in
`template.declarations` order, followed by `post_declarations` (stateful attributes, moved to the
end: 2554-2565, 976-985). Grouped closure bodies are moved into their `_$ssrGroup` arrow: a nested
root there takes its bare `var` from that arrow (fixture `ssr/jsxAttributeValues`:
`var _v$9, _v$10;` inside the group). A select's `_s$` declaration and a `_ref$` declaration hold
values that are not holes. The SSR `shape.rs` must report all of this exactly as `build.rs`
writes it.

## 3. Template building

### 3.1 Parts and holes

`SsrTemplate` (ssr/template.rs:7-82) holds:

- `parts: Vec<String>` and `values`, with `parts.len() == values.len() + 1`;
- `declarations: Vec<Option<(name, init)>>`, where `None` is a slot consumed by grouping;
- `post_declarations`, the stateful attributes, which never group;
- `groupable` names;
- `opaque` ranges, which are static `innerHTML` that `validate` skips.

`ssr_template` (2090-2236) builds them in this order:

1. `<tag`.
2. The hydration-key hole, when the element is top-level and hydratable.
3. The select's `_s$` declaration, which adds no hole.
4. The attributes from `AttrPlanner::plan_attributes` (2174-2180), in plan order.
5. The link-claim hole (2204-2207), then the option hole (2208-2216).
6. `>`.
7. The children, unless the element is void.
8. `</tag>`. SSR always writes closing tags; the `omit_*` options do not apply. Void elements get
   no close tag and no `/`.

`append_template` (template.rs:53-72) merges a nested native element's template into its
parent's: parts, values, declarations, post-declarations and opaque ranges. A template root
therefore covers its whole native subtree. Components and spread elements inside it are holes.

`group_attribute_closures` (1025-1132) runs once per top-level template, after the whole tree is
built (891-897). A contiguous run of two or more groupable values becomes
`_g$ = _$ssrGroup(() => [bodies], N)`. The values are replaced by `_g$` N times, and each body is
unwrapped from its single-return arrow (3707-3730).

### 3.2 Output

- `_$ssr(_tmpl$N, ...values)` (3103-3135) passes values only when the template has more than one
  part.
- A template with one part is declared as a string. One with several parts is declared as an
  array of strings (650-667). Neither is marked `/*#__PURE__*/`.
- A native root in an escape position with a single-part template is returned as the bare
  `_tmpl$N` identifier, with no `_$ssr` and no `uses_ssr` (955-959).

### 3.3 Where declarations go

`finalize_template` (908-1023):

- **Statement position.** This applies when `component_child_depth == 0` and the span was
  recorded by `record_statement_jsx_spans`. The output is one `var _v$ = init, _v$2 = …;` before
  the statement, with the earlier declarators split off when needed.
- **Anywhere else:**
  - Each name goes to `push_scope_var` (353-389).
  - The value becomes `(_v$ = init, …, _$ssr(…))`.
  - The names are attached when their frame closes, as one `var a, b;` unshifted into the frame:
    - a function or block-bodied arrow: `attach_var_scope_to_statements`;
    - a loop body, which is turned into a block (`attach_var_scope_to_loop_body`, 433-452);
    - an expression-bodied arrow, which is turned into a block with `return`
      (`attach_scope_vars_to_arrow`, 454-515);
    - **the parameters of an anonymous arrow that is the callee of its own call**:
      `((_v$) => …)()` (471-495).
  - A switch statement targets its function. Parameters target outside the function. With no
    frame, the names go to the program prelude (`hoisted_var_names`).
- **A legacy bug in statement position.** The `var` is placed when `process_statements` is done
  with the statement (`pending_statements`), but the first function body the walk enters before
  that (a later declarator's function, `const a = <div>{x}</div>, b = () => { f(); }`, or one in a
  value written in place, `onclick={() => { f(); }}`, which the deferred walk enters) runs
  `process_statements` itself and takes the pending declaration: legacy declares the temps at the
  top of that function, where the root cannot read them. The rebuild refuses such roots.
  Correction (slice 3a): the deferred walk enters any function the statement's output holds that
  was not processed yet, not only source ones. The output of another root of the statement takes
  the setup too: a thunk of a root lowered in place (`const a = <div>{x}</div>, b =
  foo(<div>{y()}</div>)`, compiled differently by slice 2 and refused since), a component's getters
  or ref method (`b = <Comp a={y()} />`), and a function a bare element writes in place, before or
  after the root. A statement root's temps are in its pending declaration, not in the statement,
  so nothing in them takes it.
- Component children are never in statement position: `component_child_depth` is raised in
  1425-1440. Their `var` goes to the scope that is current when the component is lowered: the
  scope around the component root, **not** the children getter the assignment ends up in.
  `hoistProps` later moves such a temp into the getter when every reference is inside it
  (`is_local_temp`, ssr/props.rs:339-363; fixture `ssr/components`, `var _v$4;` inside `_d$.get`).
- `Collector` frames intercept pushes:
  - component prop values (1222-1238);
  - class property arrows (4088-4097), which put the names in the arrow's block after the
    `this` capture.

### 3.4 Concatenation

| Piece                        | Written as                                                                                                                                                                                                                                                                                          |
| ---------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| JSX text                     | `trim_jsx_text(raw)`, **neither decoded nor escaped**: entities pass through as written (2855-2863).                                                                                                                                                                                                 |
| folded `{expr}`              | `static_jsx_expression_value` with the bindings (834-837), then `escape_html_text_expression` (`&`, `<`), or raw for `script`/`style` in HTML or under `innerHTML` (2907-2917).                                                                                                                       |
| static attribute             | ` name` when bare or when the value normalizes to empty. Otherwise ` name="…"`, escaped with `escape_html_attribute` (`&`, `"`, `<`), and with whitespace normalized for `class` and `style` (`append_ssr_static_attribute` 4419-4426; utils.rs:538-565). `={true}` is bare, `={false}` is omitted, numbers use `format_number`. |
| hole inside a quoted value   | ` key="` + hole + `"`: template-literal values, `class` and `style` objects (2448-2459).                                                                                                                                                                                                           |
| whole-attribute hole         | `_$ssrAttribute("key", v)` (set_attr 2534-2568), or the nullable `class`/`style` wrapper (2398-2413).                                                                                                                                                                                                 |
| hydration marker (§5.8)      | `<!--$-->` + hole + `<!--/-->` (3079-3095).                                                                                                                                                                                                                                                         |
| ASCII                        | Characters above U+00FF outside comments, CDATA and raw-text bodies become `&#N;`. The state carries across parts (utils.rs:878-1060). This also applies to baked spread tails (`ascii_attribute_markup`).                                                                                          |

## 4. Escaping

- **Holes use runtime `_$escape`.** Child holes get `_$escape(v)` (3377-3387) and attribute
  values get `_$escape(v, true)` (3389-3406). Both go through `escape_expression_in_place`
  (3423-3586), whose behavior depends on a `Literals` mode (4182-4204):
  - String and numeric literals are left as written at the top (`Top`), escaped statically in
    branches (`Escape`), and kept as written inside a function attribute value (`Keep`).
  - Arrows and functions: their returns are escaped (3634-3694, any depth, not entering nested
    functions).
  - Template literals: the expressions are escaped recursively, and in attributes the quasis are
    escaped statically (3588-3621).
  - Unary expressions are left as they are. Binary expressions recurse into both sides.
  - `?:` escapes both branches. `&&` escapes its right side. `||` and `??` are wrapped whole.
  - An IIFE with an arrow or function callee escapes its returns.
  - **A native JSX element is marked `wont_escape`** (3564-3571) and later lowers without a wrap.
  - A fragment that will escape itself (`<><native/></>`, 4602-4627) is left as it is.
  - Anything else is wrapped.
  - Literals with a lone surrogate are escaped at runtime.
- **Static folding into the template.** Literal attributes go through `plan_attributes`'
  `fold_confident` (attr_plan.rs:273-310, `evaluate_confident` with bindings, the same as DOM).
  Then the static branches inline them (2262-2335). For children, folded values inline as text
  (§3.4). A `textContent`/`innerHTML`/`innerText` value folds through `attr_children_value`, which
  applies `fold_confident` after the hydratable `|| " "` (2787-2821). A folded string or number is
  inlined: escaped, raw for `innerHTML` (`push_opaque`), or raw under `script`/`style`
  (3008-3025).
- **`class`:**
  - An object without spreads goes through `transform_classlist_object` (2659-2740). Static true
    keys join the quasis (escaped with `escape_html_attribute`). Computed keys become
    `_$escape(key, true)`. Other values become `cond ? "key" : ""`. The result is a string, a
    single value, or a template literal (2624-2657).
  - An all-static object therefore becomes a **literal hole** inside ` class="…"`.
  - Anything else is `_$ssrClassName(v)` inside the nullable wrapper
    `((_v$) => _v$ == null ? "" : _$ssrAttribute("class", _$ssrClassName(_v$)))(v)` (2467-2532).
    There is no `_$escape`.
- **`style`:**
  - An object without spreads becomes `_$ssrStyleProperty("k:", v)` for one entry or
    `_$ssrStyleProperties(...)` for several (2570-2622). The values are escaped with literals
    escaped. Static keys are escaped at compile time with `escape_html_attribute`. Computed keys
    (and keys with a lone surrogate) become `_$escape(key, true) + ":"`.
  - An empty object omits the attribute.
  - An object with a spread is `_$ssrStyle(obj)` (2429-2432). A value that is not an object uses
    the nullable wrapper with `_$ssrStyle`.
- **No escaping:**
  - Component calls in prop and children positions are values. A component as a child of a native
    element *is* wrapped: `_$escape(Comp(props))`. A component with ref setup becomes
    `(() => { …; return _$escape(Comp(props)); })()`.
  - Fragment children, option holes, link-claim calls, and spread-element holes (`_$ssrElement`
    escapes itself).
- **Raw text:** `<script>`/`<style>` in the HTML namespace render their children raw
  (`child_do_not_escape`, 2158-2160). In SVG or MathML content they escape (ssr/foreign.rs).
- **Quirk:** `innerHTML` sets `child_do_not_escape` **even when the element has JSX children**,
  and the attribute is otherwise dropped (2356-2363). `<div innerHTML={x}>{y}</div>` writes `y`
  unescaped.

## 5. Constructs

### 5.1 Native elements (template path, no spread)

| Construct                                                    | Output                                                                                                                                                                                      | Where                                           |
| ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------- |
| tag routing                                                  | uppercase, `_` or `$` initial, a member tag or `this` → component; a spread → `ssrElement`; otherwise a template                                                                            | 879-906, utils.rs:41-54                         |
| attribute plan                                               | `plan_attributes` with `is_ssr` drops `_hk`, turns `$key` into `_key`, **keeps `xmlns`**, drops empty containers, folds confident values, special-cases stateful properties (**renamed to the attribute even when dynamic**), then dedupes (last wins, `ref` excepted). There is no style or class splitting. | attr_plan.rs:326-428, 436-503, 1003-1013       |
| valueless / literal                                          | inline, §3.4; `$ServerOnly` is dropped in every mode                                                                                                                                     | 2262-2335                                       |
| `prop:x`                                                     | dropped, value not evaluated                                                                                                                                                                | 2262-2278, 2346-2348                            |
| `onX` events                                                 | dropped, value not evaluated                                                                                                                                                                | 2349-2351                                       |
| `ref={v}`                                                    | `var _ref$N = v` declaration, no markup                                                                                                                                                     | 2337-2344                                       |
| dynamic or opaque attribute                                  | `_$ssrAttribute("k", _$escape(v, true))`. When dynamic (`!marked && is_dynamic(check_tags = true)`, 2367-2368) it is a hoisted groupable thunk `_v$ = () => { return …; }`; otherwise it is a direct value. Stateful properties go to the post bucket. | 2367-2465, 2534-2568                            |
| template-literal value                                       | ` k="` + value + `"`; a groupable thunk when dynamic                                                                                                                                         | 2448-2459                                       |
| `class`/`style` objects, nullable forms                      | §4                                                                                                                                                                                          | 2398-2440                                       |
| `innerHTML`/`textContent`/`innerText`/`children` attributes  | Redirected into the children only when there are no JSX children and no textarea fold. The **last of these four in plan order wins** (2352-2365). `children` on a void element is dropped. Hydratable `textContent` becomes `v \|\| " "`. `textContent` is groupable. Only `children` may take `_$scope`. | 2352-2365, 2787-2821, 2989-3059                 |
| textarea `value`/`defaultValue`                              | moved into the content **literal or not** (`is_ssr \|\| is_literal`); the hole never takes `_$scope`                                                                                       | attr_plan.rs:481-490; 2925-2932                 |
| `<select value>`                                             | The attribute is removed. `_s$ = _$ssrSelect(v)` is a declaration, with `v` folded. The state is inherited by every native descendant in the same template. Holes are wrapped in `_$ssrIn(_s$, () => …)`, or `() => _$ssrIn(_s$, () => body)` for thunks (3190-3230). | 2102-2155, 2874, 2941, 2963, 3048                |
| `<option>`                                                   | `_$ssrOption(value[, select \| undefined][, own])`. The value is the `value` attribute (static via `static_jsx_expression_value`, 3283), or else the decoded text with whitespace collapsed. There is no hole under a select without a bound value. It is a groupable thunk when dynamic. | 2169-2173, 2208-2216, 3232-3351                 |
| link claim, on `a` with `href`                               | When `is_link_claim_candidate` (4504-4569): a static anchor gets `_$ssrLinkClaim(_lk$N)`, with the object hoisted. Otherwise it is `_$ssrLinkClaim({ href: _lv$, … })`, which is a groupable thunk if any captured attribute was dynamic. Each dynamic link attribute assigns `_lv$ = expr` inside its escape. A template-literal value keeps the inline quoted slot. | 2181-2207, 2369-2397, 3137-3188                 |
| children                                                     | Text as written. A nested native element merges into the template, a spread element is a hoisted hole, a component is an escaped hole. A fragment child is the error "Fragments can only be used top level in JSX" (2853). | 2823-2987                                       |
| custom elements, `is=`                                       | Nothing special: no owner, no `importNode`, and `context_to_custom_elements` is not read.                                                                                               | (no match in ssr/)                              |
| SVG/MathML                                                   | Nothing special in the output. `validate` wraps template roots in `<svg>`/`<math>` (928-936, via `dom::element::xml_wrapper_tag`).                                                     | 921-945                                         |
| `<pre>` leading newline, `noscript`                          | Not special-cased in SSR (unlike DOM).                                                                                                                                                  | —                                               |

### 5.2 Child holes

`append_children`, in order. A static `{expr}` inlines (§3.4). Any other container goes through
these steps:

1. `dynamic_child_value` (3061-3077). Dynamic means without tags, honoring the marker. A dynamic
   condition goes through `transform_condition` (the `_c$` IIFE). Any other dynamic value becomes
   the thunk `() => v`. **There is no zero-argument callee unwrap**, unlike DOM's
   `Hole::Callee`. A value that is not dynamic stays raw.
2. Escape it.
3. Wrap it in `select_scoped`.
4. In hydratable output, when the slot can allocate ids (`child_slot_allocates_ids`) and the value
   is dynamic or a function, wrap it in `_$scope(…)`.
5. Hoist it as `_v$` (2903-2948). A `{...spread}` child is the same, with `() => x` when dynamic
   (2949-2985).

### 5.3 Spread elements

`lower_spread_element` (1592-1680) emits
`_$ssrElement(tag, props, children, top_level && hydratable[, skip, markup])`.

- **Props.** A lone spread passes as it is. When it is dynamic (without tags, **marker ignored**,
  1721-1723), it passes as `inline_call_expression`: the callee of a plain zero-argument call, or
  else a thunk. With several sources the props are an **array**, not `mergeProps` (1791-1800).
  Running objects flush at each spread (1737-1757), and an empty object is pushed when there is
  none.
- **Attributes.** `spread_prop_property` (1807-1885) and the tail's `tail_attribute` (4235-4315)
  apply these rules:
  - `ref`, `prop:` and events are dropped.
  - `children` is dropped when the element has children.
  - `$key` becomes `_key`.
  - Dynamic values (`is_dynamic(check_tags = true)`, with the marker) become getters.
- **The tail.** After the last spread, static attributes **as written** (bare, a string, or a
  `{true}`/`{false}`/`{"s"}`/`{1}` literal, without folding) are baked into markup and skipped on
  every source:
  - The skip predicate is `_sk$`.
  - The markup is a string, or a thunk concatenating `_$ssrElementAttribute("k", expr)` parts.
  - Anchor link attributes, child properties, textarea values, `prop:`, `$ServerOnly` and JSX
    values stay sources.
  - Refs that call something (`calls_outside_functions`, 4377-4416) are **cloned** into the markup
    thunk: `() => (ref, "markup")` (1617-1671, 4317-4375).
- **Children** (`spread_children_expression`, 1890-2060):
  - text is decoded and escaped;
  - natives are lowered inline, with `top_level = false`;
  - components are escaped;
  - static containers register a single-string `_tmpl$`;
  - holes are escaped and scoped;
  - hydratable output with more than one significant child wraps holes in marker strings;
  - a single node passes alone, several pass as an array;
  - **the children are a thunk when hydratable or when the tag is `select`**.
- **As built** (DESIGN.md, SSR output): the plan's `Spread` with the mode-neutral bits §9.2 asked
  for (a source's `dynamic` without the marker and `plain_call`, a prop value's
  `dynamic_with_tags`, its `literal` as written and `jsx`, `$key` as `SpreadEntry::Key`,
  `RefShape::calls`, text spans). Two details the list above leaves out: a native child of a
  spread element is lowered with `top_level = false` (no hydration key, no `ssrGroup`), and under
  a raw-text element (`raw_text_close`: `script`, `style`, `noscript`, `iframe`, …) a static
  child's template and a native child's are registered without the ASCII conversion. The
  `_sk$` predicates print after the link objects. `JSX in a ref` stays refused by the plan; a
  calling ref is moved, not copied, into the markup thunk (legacy's clone is the only copy left
  in the output).

### 5.4 Components

| Aspect          | SSR output                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | Where                                  |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------- |
| call            | **`Comp(props)`**. With `sourceNames.components` it is `_$createComponent(Comp, props, "Tag"[, "loc"])`.                                                                                                                                                                                                                                                                                                                                                                                                                         | 1325-1359                              |
| callee          | shared `component_callee_expression`: built-ins become `_$Name` with the import registered on first use, member tags are kept, `this` is raw only as the root's tag                                                                                                                                                                                                                                                                                                                                                                 | shared/component_callee.rs:26          |
| props           | Source order. Namespaced keys are `ns:name`. Valueless is `true`. Strings are decoded. Spreads flush, and a dynamic spread forces `mergeProps`. A getter is used when `is_dynamic(check_tags = true)`: with an inline condition, a zero-argument IIFE body inlined, or setup statements. A JSX attribute value is the error "SSR component JSX attribute values are not implemented yet". | 1150-1290; shared/component_props.rs   |
| `ref`           | Shared `component_ref_property`: const, function or array passes through. A call becomes `_ref$` setup, which wraps the call in `(() => { var _ref$ = …; return Comp(props); })()`. An lvalue becomes `ref(r$) { var _ref$ = v; … }`. Applies only to expression containers: `ref` and `ref="x"` are props as written (`ref: true`, `ref: "x"`), which the DOM drops. | 1177-1190, 1360-1370; shared/refs.rs:36 |
| children        | `component_children_expression` (1373-1564):<br>- text is decoded;<br>- elements and fragments are lowered inline (`component_child_depth`);<br>- a dynamic container (with tags) becomes an inline condition, then `() => v`, or `_$memo(() => v)` when there are several filtered children, or the raw value when there are several and `memoWrapper` is off;<br>- one value-like child stays as it is;<br>- one element or fragment child becomes a function whose body is its value;<br>- several children become an array. | 1373-1564                              |
| children getter | `get children() { … }`, unwrapping `memo(fn)` or a function to its body, else `return v` (3826-3866), at the coverage-pragma span. The unwrap is by shape: any call whose first argument is a function gives that function's body. | 1300-1324 |
| children counts | Dynamic children are wrapped by `filterChildren`'s count (`wrap`, 1400), not by the values kept: text that does not start with a line break and trims to nothing counts, so `<Comp> \n{x()}</Comp>` imports the memo for one child whose getter unwraps it. Spans: a dynamic child's thunk and memo carry its container's (the DOM's its expression's), a text prop its attribute's (the DOM's the literal's), a single node child's `return` the node's. | 1385-1404, 1469-1480 |
| hoistProps      | Every props literal is marked by the element's span (1142), and a spread element's sources by the spread's or element's span (1741, 1778). A literal is rewritten into `new _P$N(captures…, data…)` with shared descriptors when it is inside a function, has a getter, and closes only over constant bindings declared earlier. | ssr/props.rs                           |

### 5.5 Fragments and expression roots

The fragment code is shared (`shared/fragment.rs:14-80`):

- text is decoded;
- a dynamic container becomes `_$memo(thunk)`, where the thunk is an inline condition, the
  callee of a zero-argument call, or `() => v` (`memo_wrap_fragment_child`, 2081-2088, with no
  escape). With `memoWrapper` off the thunk is used alone;
- an element is lowered with **`top_level = true`**, so it gets its own hydration key and
  grouping (4171-4173);
- zero children give `[]`, one gives the value, more give an array spanned like **the fragment**
  (DOM uses the first child's span).

### 5.6 Built-ins and `<Show>`

- Built-ins are aliased and imported like DOM. They are imported after every other helper, in
  first-use order (639-641).
- `<Show>` is rewritten by the shared `lower_show` pre-pass. The ternary is then an ordinary hole:
  for a native child it goes through `transform_condition` with a `_c$` memo; its consequent
  fragment is a nested root, escaped or left alone per §4.

### 5.7 `this`, directives, refs, events

- `this` uses the shared pre-pass and placement:
  - a class method puts `const _self$ = this;` before the statement, before its setup;
  - a function puts it at the top of the body;
  - with no function parent it wraps the root `(() => { const _self$ = this; return …; })()`,
    recorded in `module_capture_iifes` for `hoistProps` (shared/transform.rs:743-747). For a
    statement root, that arrow is the first function body the deferred walk enters, so it takes
    the root's pending temps: `(() => { var _v$ = …; const _self$ = this; return _$ssr(…); })()`
    (§3.3), and the earlier declarators do not split off;
  - a function's bare temps are unshifted when its frame closes, so they come above its capture
    (`{ var _v$; const _self$ = this; … }`); only a class property arrow puts the capture first;
  - in a class field it is an IIFE, or the top of the arrow body (4064-4130).
- Events and `prop:` are dropped. Refs on native elements are evaluated into `_ref$`. Removed 1.x
  forms (`classList`, `on:`, `use:`, …) are errors (shared/removed.rs).

### 5.8 Hydration: hydratable and non-hydratable

| Hydratable only                                                                                                                                                                                                                                                                                                                                 | Where              |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------ |
| A top-level template (a root, fragment child, component child or deferred root) starts `<tag` + `_$ssrHydrationKey()` hole as its first `_v$`. A hydratable template therefore always has a declaration, so a statement root always gets a `var`.                                                                                                | 2161-2165, 3353-3363 |
| `<!--$-->`/`<!--/-->` around each child hole when there is more than one significant child (`significant_children` + pseudo child). Nested natives and spread-element holes are not boxed. There is no `<!--#-->`.                                                                                                                              | 2846-2847, 3079-3095 |
| `_$scope(…)`: dynamic or function holes whose slot can allocate ids. Not for component holes (they are always hoisted as is), textarea folds, or `innerHTML`/`textContent`/`innerText` redirects.                                                                                                                                              | 2925-2946, 3036-3053 |
| `textContent={v}` becomes `v \|\| " "`, folded afterwards                                                                                                                                                                                                                                                                                       | 2794-2803          |
| `ssrElement` fourth argument `true` for top-level spread elements, and the children thunk                                                                                                                                                                                                                                                       | 1647-1649, 2052    |

`getHydrationKey` and `NoHydration` do not appear in the compiler (no match in `ssr/` or
`shared/`). `$ServerOnly` is dropped from templates in both variants, and stays a source prop on
spread elements.

## 6. Helper imports and prelude

`prepend_helpers` (556-698) returns early when nothing was used. Otherwise it writes, in this
order:

1. Imports, in a fixed order, each `import { name as _$name } from module_name` (578-641):
   memo (the configured name), scope, escape, ssr, ssrHydrationKey, ssrSelect, ssrIn, ssrOption,
   ssrAttribute, ssrClassName, ssrStyle, ssrStyleProperty, ssrStyleProperties, ssrGroup,
   ssrElement, ssrElementAttribute, mergeProps, createComponent, applyRef, ssrLinkClaim, then the
   built-ins in first-use order.
2. One `var _v$, _ref$, …;` holding the program-level bare vars, in push order (646-649).
3. Templates in registration order (650-667).
4. Link-attribute objects: `var _lk$N = { href: "/a" };` (669-679).
5. Skip predicates: `var _sk$N = k => k === "a" || …;` (681-691).
6. The `hoistProps` shapes: `var _m$ = Symbol(), …;`, then each `var _d$ = {…}`,
   `function _P$(…) {…}` and `_P$.prototype = Object.prototype;` (693; ssr/props.rs:111-130).
7. The body.

There is no `delegateEvents` and no `/*#__PURE__*/`. The wrapper module is never used: SSR imports
only from `module_name`.

## 7. Options that affect SSR output

| Option                                                     | Effect in SSR                                                                                                                                                                                         |
| ---------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `generate: "ssr"`, `hydratable`                            | §5.8                                                                                                                                                                                                  |
| `module_name`                                              | every import                                                                                                                                                                                          |
| `built_ins`                                                | callee aliasing, the shadow scan, `lower_show`                                                                                                                                                        |
| `wrap_conditionals`                                        | `_c$` memos in child holes (3071), inline conditions in props and children (1232, 1463), the `lower_show` gate                                                                                         |
| `memo_wrapper` (name or off)                               | The memo import name (`_$${name}`). Off means no `_c$` memo, raw multi-child component values (1477, 1504), bare fragment thunks (2083), and `lower_show` off.                                         |
| `static_marker`                                            | classification, and `marker_static` on attributes (attr_plan.rs:316-318)                                                                                                                              |
| `validate`                                                 | §1 (921-945)                                                                                                                                                                                          |
| `source_names.components` / `.locations`, `root`, `filename` | `_$createComponent(Comp, props, "Tag", "loc")` (1331-1354). `.bindings` is not read.                                                                                                                |
| `hoist_props` (default true), `dev`                        | the props post-pass. `dev` adds its receiver guard (ssr/props.rs:665-689). In SSR `dev` affects nothing else, apart from adapter defaults (`lower_show = !dev`, source names = `dev`).               |
| `lower_show`, `require_import_source`, `source_map`, `syntax` | as in DOM                                                                                                                                                                                         |
| ignored                                                    | `effect_wrapper`, `delegate_events`, `delegated_events`, `omit_quotes`, `omit_attribute_spacing`, `inline_styles`, `context_to_custom_elements`, `omit_nested_closing_tags`, `omit_last_closing_tag`, `renderers` |

`solid-diff` covers these SSR tasks (`crates/solid_diff/src/tasks.rs`): `ssr`, `ssr-hydratable`,
`ssr/source-names`, `ssr/source-map`, `ssr/no-wrap-conditionals`, `ssr/hoist-props-off`, and
`vite/ssr`, which runs lazy → transform with hydratable, `dev: false` and source maps, and no
refresh (529-591). The ledger has `jsx/ssr`, `jsx/ssr-hydratable` and `vite/ssr`.

## 8. Static-value timing in SSR

The legacy code:

- **SSR** collects a statement's bindings before visiting it (ssr/transform.rs:3976).
- **DOM** collects them after: statements.rs:69 for the var-init path, after its setup, and 89 on
  the generic path, after the statement and its deferred pass.
- Lookups (bindings.rs:214-232) fall back to the position-blind `module_constants` (238-271) for
  values and flags, but not for `is_const`/`is_function`.

The rebuild:

- `solid_semantic::bindings` already models both orders: `CollectAt::{StatementEnd,
  StatementStart}` (bindings.rs:39-47), applied in `Collector::visit_statements` (926-939).
- The DOM-only declarator-split hazard (`collect_variables`, 440-443) does not arise for
  `StatementStart`.
- Evaluation is in `static_value.rs`. The plan reads the fact through `build.rs`'s `Lookup`, which
  refuses `Visible::Unknown` ("binding the transform may not see").
- `solid_compile::transform` hard-codes `CollectAt::StatementEnd`. An SSR entry passes
  `StatementStart`.

Examples (inside a function body, so the module-constant fallback does not apply):

```jsx
// A. Earlier declarator of the same statement.
function F() { const a = "x", b = [<p>{a}</p>]; return b; }
// SSR: `a` is learned before the statement → `var _tmpl$ = "<p>x</p>"`.
// DOM: not learned yet → a hole. (solid_semantic/tests/bindings.rs, a_binding_counts_once_…)

// B. Same, with a bare JSX declarator.
function F() { const a = "x", b = <p>{a}</p>; return b; }
// SSR: folds. Non-hydratable, so no declarations and no split. In hydratable output,
// `var _v$ = _$ssrHydrationKey()` splits `const a = "x";` off first.
// DOM: the fact's split hazard → Unknown → refused.

// C. A const ref of the same statement (`is_const`, no module fallback).
function F() { const r = useRef(), v = [<Comp ref={r} />]; return v; }
// SSR: `r` is const → `{ ref: r }`.  DOM: unknown binding → `ref(r$) { var _ref$ = r; … r = r$ }`.

// D. A nested root lowered at the end of the list (same rule in both modes).
function F() {
  const el = <div>{show() && <p>{label}</p>}</div>;
  const label = "late";
  return el;
}
// <div>'s `_v$ = () => …` is hoisted before the statement, so <p> lowers at the container end,
// after `label` was learned: legacy folds "late". Source order says no binding → the fact answers
// Unknown (`learned_later`) → refused.
```

The fact's nested-root rule (`note_statement_roots`, bindings.rs:552-584) is DOM's: bare element
*or fragment* initializers and returns. SSR defers only below bare elements that have
declarations, a subset of those. Using the DOM rule in SSR can therefore only add `Unknown`
answers, and so fallbacks. It never gives a wrong fold. A mode-specific rule would recover a few
fragment cases.

`solid-diff --facts` compares SSR-mode classification (facts.rs:27-28), and now also every static
value legacy reads at a source identifier inside JSX, recorded behind legacy's `trace` feature
(`capture_static_values`), against the fact computed with the mode's timing: `StatementEnd` for
the DOM modes, `StatementStart` for SSR. On the corpus: 27,130 reads, 0 disagreements, 37
answered `Unknown` (refusals); 5,806 of the agreed reads are SSR's.

## 9. Reuse map

### 9.1 Consumable unchanged

- **Roots:** `Plans`, `RootKey`, `Root { site, this_owner, nested, parent }`, `RootSite` (SSR maps
  only `VarInit`/`Return` *elements* to statement roots), `Plans::{top_level, this_sites,
  this_capturers, show_callbacks}`.
- **Order:** `EmitOrder`, `Capture`, `CapturePlacement`, and the `Out`/`Body`/`Stmt`/`Step` shape
  vocabulary, including `Out::Clone` for the memoized left of `&&`.
- **Nodes:**
  - `PlanNode::{Element, Component, Text, Insert, Fragment}`.
  - `PlanNode::Text`, entities as written, which is exactly what SSR inlines.
  - `ElementFlags::{has_jsx_children, several_children}` (SSR's `has_children` and markers) and
    `server_only` (in progress).
- **Inserts:** `Insert::{value, kind, folded, function, spread}`, `renders_nodes` (in progress;
  the same predicate as `child_slot_allocates_ids`), and `hole` for `Hole::Condition` and
  `Hole::Thunk`. SSR reads `Hole::Callee` as `Thunk`.
- **Conditions:** `Condition`, for both `transform_condition` and its inline form.
- **Components:** all of `Component`: `Callee`, `label`, `opening_span`, `PropEntry`/`PropForm`,
  `ComponentRef` (its `Direct` decision reads the per-mode fact), `ComponentChild`,
  `children_span`.
- **Fragments:** `Fragment`/`FragmentChild` with `Hole`. The shared `lower_fragment` uses the
  callee unwrap.
- **`<Show>`:** `ShowTernary`, `ShowCallbackBody`, `show::dynamics`.
- **Attributes:**
  - `AttrSlot::Inline { Bare, Text, Folded }` for the static branches.
  - `AttrSlot::Ref`, whose value is all SSR needs.
  - `ObjectValue`/`ObjectProperty`/`ObjectKey`/`Fold` for `class` and `style` objects, with values
    folded in place.
- **Helpers:**
  - `confident::evaluate_confident`;
  - `text::{trim_jsx_text, decode_jsx_attribute_entities, decode_html_entities}`;
  - `dom::{dom_with_state, is_void_element}`;
  - the `precheck` refusals other than the textarea one.

### 9.2 Needs a mode-neutral extension

| Today                                                                                | SSR needs                                                                                                                           | Proposed shape                                                                                                                                                                   |
| ------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `AttrSlot::Write.dynamic` is without tags                                            | with tags (2367)                                                                                                                    | Store `solid_semantic::Dynamic` (both bits plus `marked`) instead of `dynamic: bool`; DOM reads `without_tags`.                                                                     |
| `SpreadEntry::Source.form` (`Marked` hides dynamic)                                  | dynamic without tags, marker ignored (1721, 1752)                                                                                   | Add `dynamic: bool` beside `form`. Built, with `plain_call`.                                                                                                                         |
| `SpreadValue::Expression { dynamic }` is without tags                                | with tags plus marker (1869-1871), and the literal **as written** for tail baking                                                   | `Expression { value, dynamic: Dynamic, written: Option<Confident> }`, where `written` is set only for a `{true}`/`{false}`/string/number literal container. Built as `dynamic_with_tags`, `literal` and `jsx` beside `dynamic`. |
| `$key` dropped in `spread_attribute`                                                 | `_key` source or tail (1832-1837)                                                                                                   | Built as `SpreadEntry::Key { span, value }`, which the DOM emitter drops.                                                                                                           |
| `children` attribute pulled out by DOM's rule (`ChildrenSource::ChildrenAttribute`, later `textContent` resets it) | the last of `innerHTML`/`textContent`/`innerText`/`children` in plan order wins, even if `children` comes first (2352-2365) | Keep every `children` attribute as an attribute slot as well, with `ChildrenSource` still DOM's answer, or record `ChildrenAttribute { slot: u32 }`. Built as `AttrSlot::Children` (folded as an attribute, else planned as a child), and `AttrSlot::Write::child` for the other three. |
| textarea default value refused (plan and `precheck`)                                 | always moved into the content, any value (attr_plan.rs:481-490)                                                                     | Plan the slot as it is and let each emitter decide (DOM refuses or folds a literal; SSR moves it). Drop the precheck refusal for SSR. Built: the plan and precheck refusals dropped for both modes, the DOM emitter's kept, `Write::child` for a runtime one. |
| `Lower::lower(key, shape)`                                                           | the placement                                                                                                                       | `Lower::lower(key, placement: Placement, shape)`, with `order::Placement` made public; DOM's emitter does the `in_place` IIFE wrap itself.                                         |
| `traverse` refuses direct JSX in a generated `var`, and defers non-element class-arrow bodies | in-place lowering at the container end; eager class-arrow bodies (§2.5)                                                        | `traverse_with(program, plans, lower, TraverseMode::{Dom, Ssr})` switching `generated_statement` and `class_field`.                                                                 |
| foreign `<script>`/`<style>` computed by legacy on the whole program                 | per element                                                                                                                         | `ElementFlags::foreign_raw_text`, computed in the plan from JSX ancestry (a port of ssr/foreign.rs); harmless to DOM.                                                                |
| option value folds                                                                   | `static_jsx_expression` (string or number only), not confident folding (3276-3288)                                                  | `Element::option_value: Option<Option<StaticValue>>`, or the emitter calls `static_jsx_expression` through the plan's `Lookup`. Built as `Element::selection` (select and option, both folds). |
| static values are `CollectAt::StatementEnd`                                          | `StatementStart`, so the plans differ per mode                                                                                      | Already in the fact; `solid_compile` passes it. This also affects the open "Client/SSR sharing" question in DESIGN.md: parse and classification can be shared, static values and plans cannot. |

**Shared helpers that lived in `solid_emit_dom`.** The crate table forbids
`solid_emit_ssr → solid_emit_dom`, so these moved down, to the crate `solid_html` (a row of its
own above `solid_plan`, which uses it too; done, see DESIGN.md): the validator and its compile
error, escaping, value normalization, element lists and the template wrapper (`xml_wrapper(tag,
xmlns)`), `dom_with_state` and `is_void_element` (from `solid_plan::dom`), and the special case
and dedupe, generic over each mode's attribute type (`NamedAttribute`) with a `server` flag:

- `validate::is_invalid_markup` (the html5ever port);
- `html::{escape_text_value, escape_attribute, normalize_attribute_value, is_child_property}`;
- `lower::xml_wrapper` (the wrapper used by `validate`);
- the stateful-property special case and the dedupe in `attrs.rs` (`special_case_properties`,
  `dedupe`), parameterized by mode, because SSR renames even when the value is dynamic.

### 9.3 SSR-emitter-only

- `SsrTemplate` parts, values, declarations and post-declarations; merging child templates;
  `_tmpl$` registration with dedup after ASCII conversion; raw-text exemptions;
  `validation_markup` and the timing of validation.
- Escaping (§4): the `Literals` modes, and `wont_escape` and self-escaping fragments, handed to
  nested roots before they are laid out. Layout is top-down, so this works.
- `_v$` hoisting:
  - statement vs expression position;
  - the `Scope.push` target: blocks, loops made into blocks, switch to its function, parameters
    to outside, IIFE-callee parameters, expression arrows made into blocks, `Collector` frames,
    the program prelude.
  - The names are fixed at layout. The placement can be applied after splicing by a scope-stack
    walk over the output, like legacy's `var_scope_stack`, and must be done before `hoistProps`.
- Attribute serialization: `ssrAttribute`; nullable `class`/`style`; `ssrClassName`; `ssrStyle`;
  `ssrStyleProperty`/`ssrStyleProperties`; class objects as template literals; inline quoted
  holes; the post bucket; dropped `prop:` and events; `_ref$`; child-property redirects; the
  textarea fold; `$key` → `_key`.
- `ssrGroup` grouping, including the reversed numbering.
- `ssrSelect`/`ssrIn`/`ssrOption`, and link claims (`_lk$`, `_lv$`).
- `ssrElement`: props array, tail, skips, ref thunk, children.
- Hydration key, markers, `_$scope`.
- The component call form, the escape of a component under a native element (and of its setup
  IIFE's return), SSR's children getter and memo rules.
- Import order and prelude (§6). The `hoistProps` post-pass.

## 10. What the plan cannot decide, and risks

Ordered by expected effort, highest first.

1. **`hoistProps`** (ssr/props.rs).
   - What it needs:
     - The final program with legacy's spans, because sites are keyed by span start (1142, 1741,
       1778).
     - A fresh `SemanticBuilder` over the output.
     - The comments' `attached_to`.
     - `taken_names`, used to tell generated temps from source names (`is_generated`).
     - `module_capture_iifes`.
   - It decides from generated code: a `_v$` declared outside a getter but used only inside it
     moves in (`is_local_temp`), and an assigned temp blocks the hoist.
   - Recommendation: port it verbatim as a post-step of the SSR `jsx` pass. It is a documented
     exception to "never analyze after changing". Legacy pays the same semantic build, so this
     should cost no performance against legacy. Make deciding it at plan time a step-7
     simplification.
   - As built (slice 3b, DESIGN.md "SSR output"): the post-order walk over the spliced output is
     kept, because the order of the captures is the order the output reads them in (a template's
     temps before its values written in place) and folded or dropped code reads nothing; the
     semantic build is not. Source identifiers keep their references into the untouched tree's
     `Scoping` (the builder copies them onto the tag and ref identifiers it writes, and clones
     with them); the generated names are described by a registry the builder and the splicer
     fill (each bare temp's root and where its `var` lands, each component's root and called
     refs, each `this` capture's placement, the module-level capture arrows); mutation is the
     source's writes minus those in dropped code plus the assignable refs' `el = r$`; "declared
     before the site" reads the declarations the walk has entered. Two legacy details matter:
     a capture arrow is transparent by span start (so an arrow called in place at the same start,
     a component's ref setup, is too), and its cleanup runs over the program after every site is
     rewritten, so a moved temp's `var` inside a body hoisted since stays. Checked by `--facts`
     against legacy's planner (each considered object's verdict, captures and moved temps).
   - Corpus impact: 1777 of the 3545 cached `.tsx`/`.jsx` files have a component with an
     expression prop (crude regex), and nearly all of those are in functions. Every SSR task but
     `ssr/hoist-props-off` needs it.
2. **`var` placement** (§3.3).
   - What makes it hard: Babel's `Scope.push` targeting over source scopes and generated functions,
     and component-children temps declared in the outer scope while assigned in a getter.
   - It shapes almost every expression-position root, including every arrow component
     `() => <div>{x}</div>`, which becomes `{ var _v$; return (…); }`.
   - It cannot be planned on the untouched tree alone (fixture `ssr/jsxAttributeValues` puts
     `var` inside a group arrow).
3. **Escaping and `wont_escape`.**
   - Escaping is a recursive rewrite over already-transformed shapes (condition IIFEs, thunks,
     groups).
   - It has three literal modes, lone surrogates, and template-quasi escaping.
   - It changes the nested root's shape: bare `_tmpl$` against `_$ssr(...)`.
   - A mismatch shows up only as bytes.
4. **Numbering inside a root.**
   - Component-child names come before the parent's hole `_v$`.
   - The nullable parameter takes a `_v$`.
   - Group runs are numbered in reverse, and grouped `_v$`s leave gaps.
   - `_ref$` is shared between elements and components.
   - The post bucket reorders declarations, which moves the walk position of nested roots.
5. **Source-map spans.** Generated nodes use, in different places, `SPAN`, `Span::new(0, 0)`, the
   element span, the attribute span or the fragment span (template declarations `SPAN`, a spread
   props array `Span::new(0, 0)`, missing children `undefined` at `(0, 0)`). Only `ssr/source-map`
   and `vite/ssr` see these, but they see every module.
6. **Spread elements.** Tail baking uses the attribute **as written**, not folded, plus ASCII
   markup. Refs are cloned into the thunk (JSX in such a ref would lower twice: refuse it). A lone
   or dynamic spread passes as a thunk, and the marker is ignored.
7. **Child properties and textarea.** The last of the four child properties wins. `innerHTML`
   turns off escaping even with JSX children. The textarea fold must not get `_$scope`.
8. **Select, option and link claims.** These are small state machines (select state inherited
   through native descendants, `ssrIn` wrapping thunk bodies, link candidates by `href` scheme and
   `target`/`rel`/`download`/`aria-current`). Corpus reach is low: `<select` in 14 files,
   `<option` in 17, `<a … href=` in 81.
9. **Validation timing.** SSR validates while lowering, post-order, on `validation_markup`, and
   skips `<html>` shells that have holes. The rebuild may refuse any module with an error, and
   legacy owns the messages.
10. **Class-field arrows and IIFE-callee parameters** (§2.5.4, §3.3). These are rare and
    mechanical.

What the plan cannot decide alone: the `var` target of a nested root (it depends on the parent's
generated functions), `wont_escape` (it depends on the parent's escape positions), grouping (it
depends on the template's value layout), and everything in `hoistProps`. The first three are
decided top-down by the SSR emitter while laying out the parent, before the nested root. The last
needs the output.

## 11. Proposed slicing for the SSR emitter

The baseline comes from the commit message of `19b01ce8a`. `jsx/dom` compiles 4561 of 4648
inputs: 2358 with templates, 1516 with components only, 687 with neither. The SSR estimates below
use the DOM slices' measured jumps plus crude regex counts over the 3545 cached `.tsx`/`.jsx`
files:

- 1838 files contain native tags and 2492 contain component tags;
- 751 have `on*={…}` handlers and 260 have `ref={…}`;
- 286 have `style={{…}}` objects;
- 266 have `<Show>` and 321 have fragments;
- 65 have native spreads and 81 have `a[href]`.

These are **estimates**. Every slice is byte-identical, and anything outside it is `Unsupported`.
Until slice 6, `hydratable` was refused, as DOM did then.

1. **Static roots and prelude.**
   - Native roots with no holes, static attributes and folded children, at every site.
   - `_$ssr(_tmpl$)`, templates and dedup, ASCII conversion, `validate`, imports, `CollectAt::StatementStart`.
   - Moving the shared helpers (§9.2) down out of `solid_emit_dom`.
   - The 687 inputs without JSX should pass immediately.
   - Estimate: about 840 inputs on `ssr`, `ssr/source-map`, `ssr/no-wrap-conditionals` and
     `ssr/hoist-props-off`, in line with DOM slice 1's 840.
   - Built: 864 inputs on every SSR task but `ssr-hydratable` (194 with templates, 670 without
     JSX roots or with the compile error legacy reports), `ssr/source-names` too (no component is
     compiled yet, so its option has nothing to name). The first fallbacks: nested roots 1482,
     components 1445, holes 241. Moving the helpers came first (step 1, 664 inputs: the modules
     without roots).
2. **Holes and attributes on native elements.**
   - Built: 1108 inputs (438 with templates, the new probes counted) on `ssr`,
     `ssr/source-names`, `ssr/source-map` and `ssr/hoist-props-off`, 1117 on
     `ssr/no-wrap-conditionals`. Left refused: memoized
     conditions (10 first fallbacks), child properties (8), textarea values (4), bound selects,
     link claims (25), and the stolen-setup bug above (1). Escaping is applied while building,
     not decided in the layout (DESIGN.md, SSR output).
   - Child holes (escape, `_c$` conditions, `_v$` in statement and expression position, `var`
     placement) and dynamic attributes (`ssrAttribute`, nullable, objects, template literals,
     post bucket, `ssrGroup`).
   - `_ref$`, dropped events and `prop:`, child-property redirects, the textarea fold.
   - Events and the whole effect machinery fall away in SSR, so this is cheaper than DOM's slice 2.
   - Estimate: about 1100 to 1250 inputs, near DOM's 1109 after its slice 2 plus object values.
     `<a href>` (link claims, about 80 files) is refused until slice 5.
3. **Components and fragments, in two steps:**
   - **3a.** `Comp(props)`, `createComponent` with source names, getters and inline conditions,
     refs (`applyRef`), children getters and arrays, `_$memo` wrapping, built-ins, `mergeProps`,
     fragments.
     - `ssr/hoist-props-off` should jump by roughly DOM's slice-3 amount (+1800, to about 2900).
     - The other SSR tasks gain only modules with no hoistable site.
     - Built: 2023 inputs on `ssr`, `ssr/source-names` and `ssr/source-map` (711 with templates,
       640 with component calls only; was 1108), 2037 on `ssr/no-wrap-conditionals`, 2969 on
       `ssr/hoist-props-off` (1051 and 1246) and on the two tasks added for it, with source maps
       and with source names, which reach the props getters the rebuild compiles only without
       `hoistProps`. A component whose props have a getter is refused while `hoistProps` is on
       (968 first fallbacks). Fixed on the way: a statement root's setup that another root of
       its statement takes (§3.3; slice 2 compiled one shape of it differently, outside the
       corpus).
   - **3b.** The `hoistProps` post-pass (§10.1). The other SSR tasks should catch up to
     `ssr/hoist-props-off`.
     - Built (after slice 4): 4320 of 4683 inputs on `ssr`, `ssr/source-names` and
       `ssr/source-map` (2099 with templates, 1533 with component calls only; was 2250), 4330 on
       `ssr/no-wrap-conditionals`, 4329 on the new `ssr/dev` (the hoisted getters' receiver
       guard). `--facts`: 21,773 objects considered, 20,099 agreed (13,752 hoisted, 2,551 temps
       moved), 1,674 kept in modules where no component writes a getter (the rebuild does not
       walk those), 0 disagreed. Refused: a component ref under `hoistProps` in a module with a
       binding named `Array` (its ref method reads `Array.isArray`, resolved as a global). A
       native element with a spread is now refused before analysis, from the plan's precheck.
4. **Nested roots, `<Show>` and `this`.**
   - The traverse deltas of §2.5.
   - `wont_escape` handed down to nested roots; group arrows and getters as `var` targets.
   - `ShowBody` and callback roots; `_self$` placement.
   - Estimate, from DOM's +934 for nested roots and +269 for `<Show>`: about 4100 inputs.
   - Built: 4320 of 4681 inputs on `ssr/hoist-props-off` and its two variants (2098 with
     templates, 1533 with component calls only), 2250 on `ssr`, `ssr/source-names` and
     `ssr/source-map` (`hoistProps` refuses 2170 first), 2172 on `ssr/no-wrap-conditionals`
     (`<Show>` stays a component there, its getters `hoistProps`'). Memoized conditions came with it: `<Show>` in a
     native element needs the hoisted `_c$`. Escaping stayed a build-time rewrite: a single-part
     nested template's bare `_tmpl$` affects only the `ssr` import, which the builder requests.
     Found on the way (§4): legacy returns a nested single-part template's name before placing
     its temps, dropping a ref's (refused); one wrapped dynamic component child without a memo
     helper unwraps a call by shape (refused, no SSR task has the helper off); a module-level
     statement root's temps go into its `this` capture's arrow (§5.7).
5. **Spreads and the SSR-only elements.**
   - Built so far: link claims (after slice 3b): 4390 of 4683 inputs on `ssr` (was 4320), the
     static anchors' `_lk$` objects in the prelude, the dynamic ones' `_lv$` temps declared bare
     with the root's in-place temps. Spreads (after slice 6): the whole `ssrElement` path,
     hydratable forms included; 4509 of 4685 inputs on `ssr` (was 4391). The plan's syntactic
     spread refusal (`Prechecked`, `solid_emit_ssr::precheck`) is gone with it. Child
     properties and the `children` attribute (after spreads): 4557 inputs on `ssr`. Two details
     the table in §5.1 leaves out: a whitespace text child counts as JSX children (the child
     property is then dropped), and a `textContent` hole is groupable, so `ssrGroup` can take
     one that is not a thunk (its value then runs inside the group, as legacy writes it).
     Textarea values (after child properties): 4568 inputs on `ssr`; a string value is escaped
     before it is trimmed (Babel makes it JSX text), the replacement is never boxed or scoped.
     Bound selects and options (after textarea values): 4599 inputs on `ssr`. Not in the table
     above: an option's hole copies its `value`/`selected` expression and its one runtime
     child, which stay in the output too; a dynamic option hole is groupable like an attribute
     thunk; a select's `value` string is passed as written (entities not decoded).
   - Left refused after these (decided not clean): JSX the output drops (`traverse`'s
     "JSX dropped from the output", 15 first fallbacks): accepting it in SSR mode exposes an
     ordering difference in class property arrows (probe dom-nested-class-fields: legacy lowers
     the roots in an arrow's expression body before a later field's component getter), which
     needs its own traversal work; the stolen setup (legacy declares the temps where the root
     cannot read them), a legacy bug that would have to be reproduced (issue draft 08); the
     `<Show>` callback refusals, which the DOM shares (plan-level). The dropped nested ref
     (legacy writes `_tmpl$N` and drops the temps, decided by the parent's escaper after the
     layout) is matched since: a server render never calls a ref, so only the ref expression's
     evaluation goes.
   - Not taken yet, each needing more than the emitter: the child properties (`innerHTML`,
     `textContent`, `innerText`) and the `children` attribute need the plan to keep every one of
     the four with its position (SSR's last one wins, where the DOM promotes `children` alone) and
     to plan a redirected value as a child, with its condition; a textarea's value is the same
     redirect, any value (the plan refuses a literal one today); a bound `<select>` and its
     `<option>`s thread `_$ssrIn` through every hole builder of the template; spreads are the
     whole `ssrElement` path (props arrays, the baked tail, `_sk$` skips, the ref thunk,
     children). A native spread element is refused before analysis, from the plan's precheck.
   - `ssrElement` (props arrays, tail, `_sk$`, ref thunk, children), `<select>`/`<option>`,
     link claims, foreign `<script>`/`<style>`.
   - DOM's first fallbacks for spreads were 94 to 130 files.
   - Estimate: about 4450 to 4550, close to DOM's current 4561.
6. **Hydratable.**
   - `ssrHydrationKey`, markers, `_$scope`, `textContent || " "`, the `ssrElement` flag and
     children thunk.
   - Coordinate with the in-progress hydratable DOM work, which shares `renders_nodes`,
     `function` and `server_only`.
   - `ssr-hydratable` and `vite/ssr` go from 0 to about the `ssr` count. `vite/ssr` also needs the
     source-map spans (§10.5) and the lazy pass, which is already rebuilt.
   - Built (after link claims): the key, the markers and `_$scope` from the plan's
     `several_children`, `renders_nodes` and `function`, no plan change; `ssr-hydratable` 4390 of
     4683 inputs (the `ssr` count), `ssr-hydratable/source-map` (`vite/ssr`'s transform on its
     own) the same, `vite/ssr` compared with its transform rebuilt. `textContent || " "` and the
     `ssrElement` forms wait for child properties and spreads.

`ssr/source-names` follows each slice once 3a has `createComponent` labels and locations.
`ssr/source-map` follows each slice only if spans are matched from slice 1 on, so build span
parity into every slice rather than leaving it for the end.
