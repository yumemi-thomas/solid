# Legacy TSRX inventory

> **Archived.** This inventory describes `crates/solid_legacy`, which was deleted on `rebuild-22-legacy-deleted` (`docs/legacy-removal.md`); the paths and line numbers it cites no longer exist. It still explains why the rebuild does what it does.

What the legacy compiler (`crates/solid_legacy`) does with TSRX, what of it shows in the output,
and how migration step 6 ("TSRX lowered directly") can replace it byte for byte. Paths are
relative to `packages/compiler/crates/solid_legacy/src/` unless they say otherwise. Line numbers
are for branch `rebuild-7-ssr` as of commit `c62aa9acd`.

Claims marked **observed** were checked by running the worktree's prebuilt `compiler.node`
(built 2026-11-29 22:13) with `SOLID_COMPILER_PIPELINE=legacy`. The napi `transform` export calls
legacy anyway (`src/exports.rs:221-224`). Claims marked **unverified** are read from the code
only, without being run.

## 1. What TSRX is here

### Syntax

TSRX is TypeScript with markup and template statements. The constructs Solid's frontend accepts
are listed in `tsrx/semantic.rs:19-43`:

| Construct | Example | Lowered to (`tsrx/lower.rs`) |
| --- | --- | --- |
| Statement container | `function F() @{ const a = 1; <div/> }` | a function body that ends in `return <render>` |
| Code block (expression or child) | `@{ setup; <b/> }` | `(() => { setup; return <b/>; })()` (`lower.rs:273-297`) |
| `@if` / `@else if` / `@else` | `@if (a) { <b/> } @else { <i/> }` | `<Show when fallback>`, or `<Switch fallback><Match when>…` for a chain (`lower.rs:450-503`) |
| `@for` | `@for (const x of xs; index i; key x.id) { … } @empty { … }` | `<For each keyed fallback>{(x, i) => …}</For>` (`lower.rs:349-403`) |
| `@switch` / `@case` / `@default` | `@switch (k) { @case 1: { <u/> } @default: { <s/> } }` | `<Switch fallback><Match when={k === 1}>` (`lower.rs:405-448`) |
| `@try` / `@pending` / `@catch (err, reset)` | | `<Errored fallback={(err, reset) => …}><Loading fallback>…` (`lower.rs:299-347`); with no binding the parameter is `_e` (`lower.rs:329`) |
| Dynamic tag | `<{as} class="x">…</{as}>` | `<Dynamic component={as} …>` (`lower.rs:1460-1502`) |
| Shorthand attribute | `<Input {value} />` | `value={value}` (`lower.rs:1435-1458`) |
| Raw-text `<script>` | `<script>…</script>` | its child becomes a string literal of the authored payload (`lower.rs:1411-1426`) |
| `<style>` | `<style>.a { … }</style>`, `<style ref={r}>` | removed, and becomes scoped CSS, a hash class on owned elements, and ref setups (§2.3) |

Authored lazy destructuring (`&{…}`, `&[…]`) is rejected with "Solid's TSRX frontend does not
support authored lazy destructuring; keep property and accessor reads explicit"
(`semantic.rs:465`). So are `return`, `break` and `continue` that escape a template block
(`semantic.rs:842-955`), and a destructured `@for` item together with `index` or `key`, or a
destructured `@catch` binding (`semantic.rs:239-243`).

### The parser

The parser is third-party: the `tsrx-org/oxc` repository, pinned at rev `218e90ed`
(`solid_legacy/Cargo.toml:18-25`, `Cargo.lock:1855-1877`). It is made of three crates:

| Crate | Size (lines) | Depends on | Role |
| --- | --- | --- | --- |
| `tsrx_syntax` | 13,471 | `unicode-id-start` only | Lossless scan (`scan_for_parser`), and a projection to legal TSX with marker scaffolds (`project_for_parser`) |
| `tsrx_parser_engine` | 19,544 | `tsrx_syntax`, `tsrx_tape_schema`, `oxc_adapter` → git oxc **0.140** (rev `8e0ed2eb`) | Scans and projects, parses the projection with oxc 0.140, and rebuilds the authored ESTree+TSRX tree into a `FlatTape` (`tsrx_parser_engine/src/pipeline.rs:1-30, 88, 206`) |
| `tsrx_tape_schema` | 7,124 | none | `FlatTape`: flat, string-keyed records; scalars are JSON spellings |

No oxc type crosses into the compiler: the engine runs its own oxc 0.140, and the compiler uses
crates.io oxc 0.160. DESIGN.md (lines 151 and 624) still says "oxc 0.144"; that is stale.

### Entry points

The `tsrx` cargo feature exists both in the host (`Cargo.toml` `[features]`:
`default = ["node", "tsrx"]`, `tsrx = ["solid_legacy/tsrx"]`) and in legacy
(`solid_legacy/Cargo.toml:9-20`). It gates `mod tsrx` (`lib.rs:37-38`) and the typecheck
exports (`lib.rs:45-49`). The scoped-style engine `pub mod style` (`lib.rs:35`) is **not** gated.

| Surface | What it does with TSRX |
| --- | --- |
| `transform` (napi) | Routes on `syntax`: `"tsrx"` forces TSRX, `"jsx"` refuses it, and anything else means "auto", which picks TSRX for names ending in `.tsrx` (`node_adapter.rs:246-252`, `compiler.rs:302-334`). Returns `css` and `cssHash`. |
| `compile` (Rust) | The same, through `compile_inner`. Without the feature it fails with "TSRX sources require a @solidjs/compiler build with the `tsrx` feature" (`compiler.rs:312-317`). |
| `compile_program` (Rust) | Never TSRX; it takes an already-built program (`compiler.rs:251-268`). |
| `projectTsrxForTypecheck` (napi) | A TSRX-only typecheck projection, always on legacy (`src/exports.rs:77-85` → `node_adapter.rs:62-133` → `tsrx/tooling.rs:89-130`). |
| `transformLazy`, `transformRefresh`, `transformDirectives`, `transformSourceNames` | Never TSRX. A `.tsrx` name is parsed as TSX, because these passes expect code a JSX transform has already produced (`config.rs:120-144`). The rebuild does the same (`solid_syntax::lenient_source_type`, `crates/solid_syntax/src/lib.rs:108-112`). |

The rebuilt `transform` refuses TSRX before parsing (`crates/solid_compile/src/lib.rs:344-346`,
reason `"TSRX syntax"`). `src/rebuilt.rs:170-174` computes `tsrx` with the same rule as legacy.
The rebuilt `Output` has no `css`: `to_napi` sets `css: None, css_hash: None`
(`src/rebuilt.rs:10-17`).

### Coverage: tasks and inputs

- **Inputs.** There are 38 TSRX inputs: `packages/babel-plugin/test/__tsrx_{dom(23),ssr(8),universal(5),runtime(2)}_fixtures__/*/code.tsrx`,
  629 lines in all. `solid_diff` picks them up through `babel_fixtures`
  (`crates/solid_diff/src/inputs.rs:70-102`) as `InputKind::Tsrx`, named `<case>.tsrx`, so
  `conditionals.tsrx` names three different sources. The corpus ledger (`corpus/ledger/*.json`)
  holds **no** `.tsrx` file. No probe in `crates/solid_diff/probes` is TSRX.
- **Tasks** (`crates/solid_diff/src/tasks.rs:75-85`). The suite folder chooses nothing, so every
  input runs all 39 `jsx/*` tasks. Inputs also get `lazy`, `vite/client-dev`, `vite/ssr` and
  `tsrx-projection` (TSRX only). They do not get `refresh` (JSX only), `source-names/*` (excluded
  for TSRX), or `server-fn/*` (no input mentions `"use server"`).
- **`--facts`** compares JSX inputs only (`crates/solid_diff/src/facts.rs:123`).
- **What the inputs do not cover.** None has a `<style>` or a raw `<script>`, so CSS extraction,
  `cssHash`, style refs and the class injection have **zero** corpus coverage. They are covered
  only by legacy unit tests (`compiler.rs:785-1000`, `style/tests.rs`), host tests
  (`tests/tsrx_frontend.rs`, `tests/style_engine.rs`) and JS tests (`__tests__/tsrx-*.test.js`).
  Comments appear in one input (`lexicalTraps`), static markers in none, and dynamic tags in two
  (`dom/dynamicTags`, `universal/dynamicTags`). Four inputs are errors: `dom/lazyDestructuring`,
  `dom/lazyScopes`, `ssr/lazyDestructuring` and `ssr/lazyScopes` (**observed**).
- **Benchmark.** `benches/compile.rs:72-74, 184-187` has a `tsrx_dom` bench over the DOM
  fixtures. The rebuild must not regress it.

## 2. Legacy's pipeline, step by step

The compile route is `compile_inner` → `tsrx::run_compiler_frontend` (`tsrx/mod.rs:51-62`) →
`compile_lowered` (`compiler.rs:338-492`).

### 2.1 Parsing (`tsrx/mod.rs`)

1. `parse_tape` (`mod.rs:64-72`): `TsrxParseOptions { filename, include_ts_fields: true }`.
   The filename defaults to `"input.tsrx"` (`mod.rs:56`).
2. `parse_source` (`mod.rs:183-196`): an ASCII source uses `parse_tsrx_with_options`, anything
   else the UTF-16 route (`parse_tsrx_utf16_with_options`). An engine failure becomes
   `"TSRX parse failed: {error:?}"`, which is the **`Debug` format of a third-party type**.
3. `take_parse_tape` (`mod.rs:89-107`): anything other than `Complete` returns the engine's first
   diagnostic (`mod.rs:237-270`) as `"{message} ({line}:{column})"`. The line is 1-based and the
   column 0-based in UTF-16 units. A UTF-16 diagnostic is converted approximately
   (`mod.rs:299-308`). On the UTF-16 route, every `start` and `end` in the tape is rewritten to
   UTF-8 bytes (`mod.rs:200-235`).
4. `lower_semantic` (`mod.rs:109-119` → `semantic.rs:439-589`) is one `tape::walk`. It builds
   the typed IR `SolidTsrxModule`: control flow (`CodeBlock`, `If`, `For`, `Switch`, `Try`),
   template sites (dynamic element, raw script, style element, shorthand attribute), and
   embedded regions. The IR holds `Node<'t>` references into the tape, and its errors are
   `"{message} ({line}:{column})"`.

The typecheck route uses `TsrxParseRecovery::Editor` and accepts a `Recovered` tape
(`mod.rs:74-87, 121-131`).

### 2.2 Building the oxc tree (`tsrx/leaf.rs`, `tsrx/lower.rs`)

Legacy does **not** deserialize the tape. It parses the source a second time with oxc 0.160
and rewrites that tree:

1. **Leaf program** (`leaf.rs:27-68`). It calls `tsrx_syntax::scan_for_parser` and
   `project_for_parser` itself, the same steps the engine already ran inside. It parses the
   projected legal-TSX text once with oxc 0.160 (`SourceType::tsx()`, `preserve_parens: true`).
   `ParenthesesNormalizer` (`leaf.rs:284-303`) then unwraps every `ParenthesizedExpression` and
   records authored outer→inner aliases. The scaffold carries markers named
   `{prefix}W{n}_`, `S`, `D`, `A`, `Z`, `C` and `H{n}_` (`leaf.rs:74-76`, `lower.rs:1508-1518`).
2. **Semantic → JSX** (`lower.rs:38-218`). `Lowerer` (`lower.rs:255-753`) builds each control
   construct's generated JSX with `AstBuilder`. Authored leaves (tests, iterables, keys,
   patterns, statements) are **cloned** out of the leaf program by authored span:
   `LeafProgram::expression`, `binding_pattern` and `statement` (`leaf.rs:116-163`). Each lookup
   visits the whole program, so the cost is O(leaves × nodes). The clones are then
   `SpanRebaser`-ed.
3. **Scaffold passes, in this order:**
   1. `TemplateScaffoldReplacer` (`lower.rs:1354-1506`): raw scripts, shorthand names, and
      dynamic tags to `Dynamic`/`component`.
   2. `StyleScaffoldLowerer` (`lower.rs:1149-1352`): style actions and hash injection.
   3. `leaves.rebase()`: spans to authored.
   4. `ScaffoldReplacer` (`lower.rs:1535-1655`): replaces the marker calls and statements with
      the lowered expressions. It finds statements by anchor through `remove_near`, which is a
      **fuzzy** `abs_diff <= 2` match (`lower.rs:1657-1667`).
   5. `ParserScaffoldFinder`: fails if any marker is left.
   6. `DynamicElementAnchorer` (`lower.rs:1727-1767`).
   7. `FunctionCodeBlockFinalizer` (`lower.rs:1769-1813`).
   8. `StyleOwnerLowerer` (`lower.rs:981-1113`), whose owner match is also fuzzy: `abs_diff <= 2`
      at `lower.rs:1006-1017`.
   9. `AuthoredJsxTextSanitizer` (`lower.rs:1128-1146`). If a `JSXText`'s span does not read
      its raw text, it is re-anchored to the **nearest occurrence of that text anywhere in the
      source**. If there is none, the span becomes `Span::default()` and `raw` is cleared.
4. `LeafProgram::finish` (`leaf.rs:93-112`) keeps only comments whose span maps to authored
   bytes, rebases their `attached_to` (through the parenthesis aliases), and sets
   `program.source_text` to the authored source.

**How spans are set:**

- Authored leaves get authored spans through `LeafMap::authored_span` (`leaf.rs:206-237`). A
  span that crosses a synthetic segment, or does not map, becomes `Span::default()`
  (`leaf.rs:378-395`).
- Generated control-flow nodes get `generated_span(origin) = (start, start)` (`lower.rs:785-787`).
  These are `Show`, `For`, `Switch`, `Errored`, `Loading`, their attributes and containers,
  code-block IIFEs, and `For`'s children arrow.
- Some generated nodes get `Span::default()` directly: block IIFEs, fragments of several
  renders, JSX children wrappers, style setups and class maps, `Dynamic` names, and shorthand
  names.
- Some generated nodes get a **non-empty authored span**:
  - each `<Match>` element, its `when` attribute, its tag identifiers and its `===` take the
    span of the arm's block (`lower.rs:420-441, 476-496`, through `AstBuilder::expression_jsx_element`,
    `shared/ast_builder.rs:752-772`, which puts one span on the element, both names and the
    opening and closing elements);
  - the `@catch` callback takes the catch clause's span (`lower.rs:336-337`);
  - the `keyed` arrow takes the key expression's span, and `GeneratedSubtreeUnspanner` unspans
    its parameters (`lower.rs:362-370`);
  - a `JSXText` render entry becomes a string literal with the text's span (`lower.rs:596-609`).

### 2.3 CSS extraction (`tsrx/style_projection.rs`, `style/`)

`style_projection::plan` (`style_projection.rs:41-47`) runs **before** the tree is built
(`mod.rs:59-60`). It walks the tape (`style_projection.rs:110-147`).

- **Owners.** A native render root, a `JSXElement`/`JSXFragment`, or a code block whose render
  is native owns the `<style>` among its structural children (`style_projection.rs:182-237`).
  More than one style in an owner is an error: "TSRX fragments can only have one style tag",
  reported at the second tag (`style_projection.rs:193`). `@for` bodies and `@try`'s `@pending`
  are boundaries (`style_projection.rs:130-147`, the test at `compiler.rs:931-964`).
- **Payload.** The payload is the authored bytes between `>` and `</`. They must equal the
  tape's decoded `css` field, or the error is "TSRX parser returned stylesheet bytes that do not
  match the authored source" (`style_projection.rs:256-291`).
- **Engine.** `style::compile_style_with_class_map_selectors` (`style/mod.rs:138-196`).
  - **Hash:** `"tsrx-" + sha256("{filename}:{line}:{column}:{css}" with '\r' removed)[..8]`
    (`style/mod.rs:142-147`; the hand-written SHA-256 is at `style/hash.rs`). Here `filename`
    is the option exactly as given (or `"input.tsrx"`), so an absolute path makes the hash
    machine-dependent. `line` is 1-based and `column` 0-based UTF-16, both of the `<style`
    start.
  - **Scoping:** each selector compound gets `.{hash}`; unused selectors are commented
    `/* (unused) … */` (`style/analysis.rs`, `style/render.rs`); `:global(...)` is validated
    (`style/analysis.rs`).
  - **CSS text:** the source before the first item, then the rendered items, then the source
    after the last item.
- **Output.** `css` is the stylesheets joined with nothing; `css_hash` is the hashes joined with
  `" "`, or `None` (`style_projection.rs:89-107`). Every TSRX compile returns `css: Some("")`
  even without a style, while JSX returns `None` (the test at `compiler.rs:894-904`).
- **Class rewriting** (`lower.rs:1214-1290`):
  - `class="a"` becomes `"a {hash}"`;
  - `class={e}` becomes `` `${e} {hash}` ``;
  - a bare `class` becomes `"{hash}"`;
  - with no class, a `class="{hash}"` attribute is appended at the end of the attributes;
  - components and dynamic tags get `class: "{hash}"`.

  **Observed:**
  `` _$effect(() => `${value} tsrx-43cefedf`, …) `` and `<div class="used tsrx-43cefedf">`.
- **Style refs** (`lower.rs:800-979`, `style_projection.rs:304-336`):
  - a direct target becomes an assignment, `styles = { "foo": "{hash} foo" }`;
  - a callback becomes a call;
  - anything else becomes `let _tsrx_style_ref_N = target; if (typeof … === "function") … else if (… && typeof … === "object") { if ("current" in …) … }`.

  `N` starts at 1 and skips every identifier name in the tape. The setups go before the
  owner's `return`, or into an IIFE around the owning JSX. An expression-position `<style>`
  becomes the class-map object (`StyleAction::ClassMap`); a non-owner `<style>` is emptied
  (`EmptyElement`).

### 2.4 Typecheck projection (`tsrx/tooling.rs`, `project.rs`, `source_map.rs`, `names.rs`)

`project_tsrx_for_typecheck` (`tooling.rs:89-130`) works like this:

1. It runs the recovering frontend and **text-projects** the IR to TSX. `project.rs` (1,164
   lines) mirrors `babel-plugin/src/tsrx/desugar.ts`, and the emission is append-only with a
   `ProjectionMap`.
2. It re-parses the projection with oxc 0.160 (`mod.rs:151-165`) and injects
   `import { For as __tsrx_For, … }` helpers, named with `Names` (`tooling.rs:26-34, 133-…`,
   `names.rs`).
3. It runs codegen with a map, then composes the map back to authored TSRX
   (`source_map.rs::compose`, `exact_mappings`).

It returns `code`, `source_map`, exact `mappings`, `css`, `css_hash` and `embedded_regions`. The
napi adapter converts offsets to UTF-16 (`node_adapter.rs:73-133`). This route is independent of
the JSX transform. `solid_diff` compares it in the `tsrx-projection` task
(`crates/solid_diff/src/tasks.rs:544-563`).

### 2.5 Entering the JSX transform (`compiler.rs:338-492`)

The lowered `Program` goes through the same back half as JSX, in this order:

1. **`requireImportSource` gate** (`compiler.rs:348-361`). It reads the retained comments, and
   on a miss returns the **authored TSRX source** with `css`/`cssHash`. The style errors have
   already fired by then, because the frontend ran first.
2. **`clear_generated_spans(&mut program, options.source_map)`** (`compiler.rs:363-366`,
   `tsrx/spans.rs:12-38`):
   - without source maps, **every** span is set to `Span::default()` (`AllSpanClearer`);
   - with source maps, every **empty** span (`start == end`) becomes `(0, 0)`
     (`GeneratedSpanClearer`). That includes authored empty spans, if any exist.
3. `anchor_coverage_pragmas` (`shared/component_children.rs:358`).
4. `lower_show` (`compiler.rs:370-378`), which also rewrites the TSRX-generated `<Show>`.
5. The mode transform: DOM, SSR (with `hoist_props`), universal, or dynamic
   (`compiler.rs:380-468`). Nothing is TSRX-specific here; the transforms see only Solid JSX.
6. Codegen (`compiler.rs:470-481`) with
   `source_map_path = filename.unwrap_or("input.tsrx")`. The rebuild's fallback is
   `"input.jsx"` (`crates/solid_compile/src/lib.rs:416`), which matters only for a forced
   `syntax: "tsrx"` with no filename.

### 2.6 Source maps

There is no composition on the compile route: oxc codegen maps straight from the program's
spans to the authored source (`sourcesContent` is the authored text). oxc_codegen 0.160 maps
only **non-empty** spans (`oxc_codegen-0.160.0/src/lib.rs:1157-1163, 1171-1190`). So `(s, s)`
and `(0, 0)` look the same in a map: generated `Show`/`For`/IIFE output is unmapped, and
`Match`, `===`, the catch callback, the key arrow and the text literals map to their authored
spans. `compose_source_map` (`mod.rs:168-181`) serves only the typecheck route.

## 3. Output-observable quirks

| # | Quirk | Where | Observed effect | Must the rebuild reproduce it? |
| --- | --- | --- | --- | --- |
| Q1 | `css: ""` and no hash on every TSRX output; `null`/absent on JSX | `compiler.rs:292-299` | `css=""` | **Yes.** `Output` needs `css`/`css_hash`, compared by `route` (`src/exports.rs:41-43`). |
| Q2 | The `requireImportSource` miss returns the authored source plus `css` | `compiler.rs:348-361` | (code) | Yes, and trivially. |
| Q3 | The hash includes the filename string as given, and `line`/`column`/CSS with `\r` removed | `style/mod.rs:142-147` | `/x/style.tsrx` gives `tsrx-43cefedf`, `/y/style.tsrx` gives `tsrx-04cafcbe` | Yes, by moving the engine (§6). |
| Q4 | CSS text, unused-selector comments, class-map order (sorted), `class` rewriting forms, `_tsrx_style_ref_N` numbering, ref setup shape and placement | §2.3 | `styles = { "foo": "tsrx-9d393f1d foo" };` | Yes. |
| Q5 | Without source maps, comments are dropped except those attached at offset 0. Codegen prints by `attached_to == node.span.start` (`oxc_codegen-0.160.0/src/comment.rs:104-145, 195`), and every node start is 0. | `spans.rs:13-16` | `lexicalTraps`: `// @{ …` and `/* @if … */` gone without a map, printed with one | **Not by faking spans.** Refuse, or change legacy first (§8, S5). |
| Q6 | Without source maps, `/*@static*/` markers are ignored: `leading_comment_is(source, 0, 0)` reads `""` (`shared/utils.rs:282-297`, `shared/classify.rs:42-63`) | same | `_$insert(_el$, () => props.x)` without a map; `_$insert(_el$, /*@static*/ props.x)` with one | Same as Q5. |
| Q7 | Without source maps, dev `loc` is `"file:1:1"` for every element and component. With maps it is real, except generated nodes (`Show` …), which stay `1:1`. | `shared/location.rs:101-103`, `dom/template.rs:396-405` | `"Comp", "x/devloc.tsrx:1:1"` vs `:4:5`/`:6:7`; `"Show", "…:1:1"` in both | The map-mode value falls out of the right spans (generated nodes at `(0,0)`). The non-map `1:1` everywhere: refuse or fix legacy (S5). 21 of 38 inputs differ between dev and dev-with-map (**observed**). |
| Q8 | Without source maps, transform errors point at `(1:1)` | `shared/removed.rs:70`, `dom/template.rs:300`, `ssr/transform.rs:937` | `classList` error `(1:1)` vs `(3:11)` with a map | Same as Q7. |
| Q9 | Built-in shadowing is keyed by `span.start` (`shared/bindings.rs:354, 531-534`). Every generated empty-span tag sits at 0, so **one** shadowed generated tag makes **all** of them shadowed. With maps that holds among the empty-span generated tags (`Match` has a real span, so it escapes); without maps it holds among all tags. | `bindings.rs` | A local `const For` in `A` turns `B`'s `@if`/`@switch` into bare, unimported `Show`/`Switch` (both modes) and `For` (non-map, other file) | **No.** It is a legacy bug (a `ReferenceError` at runtime). The rebuild keys by `NodeId` (`crates/solid_semantic/src/shadowing.rs:28-35`), so it must **refuse** when the collision condition holds. |
| Q10 | A generated tag captures any user binding of `Show`/`For`/`Match`/`Switch`/`Errored`/`Loading`/`Dynamic` in scope (bindings pass through as authored) | `lower.rs` | `import { Show } from "./mine"` makes `@if` call the user's `Show` | Yes. It is semantic, and the rebuild's scoping gives it for free. |
| Q11 | The tree shape: code-block IIFEs, block IIFEs with setup, multi-render fragments, `keyed={false}` for index-only loops, `@default` hoisted to `Switch`'s `fallback`, a single-branch `@if` → `Show` | `lower.rs:263-753` | `(() => { const label = …; return <strong/>; })()` | **Yes.** Numbering, templates and taken names all follow it. |
| Q12 | The catch parameter `_e` is fixed and not deduplicated | `lower.rs:329` | (code) | Yes. It is part of the tree. It also enters `TAKEN_NAMES`. |
| Q13 | Generated numbering (`_el$N`, `_tmpl$N`, `_c$N`) follows legacy's walk over the **lowered** tree. TSRX adds no counters of its own except `_tsrx_style_ref_N`. | `shared/transform.rs` | `_el$3`, `_el$5` gaps (the same as JSX) | Yes, by building the same tree and the same span layout (§4). |
| Q14 | Text: `JSXText` render entries become string literals of the decoded tape `value`. Template text of authored elements comes from the oxc 0.160 scaffold parse, the same as JSX. | `lower.rs:596-609` | (code) | Yes. |
| Q15 | The text-span re-anchoring heuristic, and fuzzy statement/owner anchors | `lower.rs:1128-1146, 1657-1667, 1006-1017` | none in the corpus | Yes, verbatim in named places, or refuse when the exact match fails. |
| Q16 | Error messages, in order: the engine diagnostic `"{msg} ({l}:{c})"`; `"TSRX parse failed: {Debug}"`; `"TSRX scan failed: {Debug}"` / `"TSRX projection failed: {Debug}"` (`leaf.rs:28-37`); semantic errors; style errors (engine message, offset from the payload start); invariants `"TSRX direct lowering invariant failed: …"` and `"Unable to load authored TSRX expression at {a}..{b}"` | §2.1, `lower.rs:220-222, 611-664` | `unterminated regular expression literal starting at byte 54 (4:3)`; the `@for` destructuring message `(2:14)` | **Yes**, for every message the rebuild can raise. Reuse the engine and the message code. Invariants should stay unreachable. |
| Q17 | The `source_map_path` fallback is `"input.tsrx"` | `compiler.rs:473-477` | n/a | Yes (a one-liner). |

Quirks Q5 to Q9 exist only because of the zeroed spans. None of them appears in Babel's TSRX
output in the same form. Babel drops all comments (`babel-plugin/src/tsrx/estree-to-babel.ts:1-9, 443`)
but keeps `loc`. The parity harness normalizes comments (`__tests__/parity/harness.js:5, 489`),
so keeping them would not move a parity verdict. I have not checked how dev `loc` shows in the
Babel verdicts: **unverified**.

Measured over the 38 inputs (**observed**, `p6` in the scratchpad): non-map output equals map
output in DOM and in SSR for 37 inputs, all but `lexicalTraps` (Q5). In dev, the outputs differ
for 21 inputs (Q7).

## 4. The span problem

The rebuild's facts and plans are keyed on `NodeId`/`SymbolId`. That part is safe: NodeIds are
assigned by `SemanticBuilder` after the TSRX lowering, which happens inside `syntax`, so they
are final. Several structural decisions, however, use **spans as an index**. They assume that a
parent's span covers its children's spans, and that roots have distinct spans. Parsed source
satisfies both; generated TSRX nodes do not. Generated nodes must print with legacy's spans,
`(0,0)` where legacy ends up with `(0,0)` in map mode, or source maps (§2.6) and dev `loc`
(Q7: generated `Show` prints `1:1`) differ. With such spans:

| Place | Assumption | What breaks with empty generated spans |
| --- | --- | --- |
| `solid_plan::traverse`, `State::holds_pending` (`crates/solid_plan/src/order.rs:539-553`), used by `Walker::visit_statement`/`visit_expression` (`order.rs:1150-1167`) and at `order.rs:697, 756, 840, 940` | A subtree with no pending root inside its span can be skipped | A generated IIFE/arrow/`For` with span `(0,0)` "holds" nothing. The walk skips it, the authored roots inside are never lowered, and the result is `"JSX dropped from the output"` (`order.rs:285-296`) or a wrong order. |
| `pending_roots` / `spans`, keyed `(start, end, kind)` (`order.rs:247-262, 1068-1076`) | Roots have unique spans | Generated roots that share a span collapse into one key. |
| The `jsx` pass splice prefilter, `nested_spans` (`crates/solid_emit_dom/src/build.rs:146-156`) | A nested root lies within the expression's span | A nested root under a generated wrapper is not spliced. |
| SSR `callback_bodies` keyed `(start, end)` (`crates/solid_passes/src/jsx/ssr.rs:59, 201`); DESIGN's "`ShowCallbackBody` … found by its span" | Unique spans | Collisions. TSRX `@if` never creates a callback child, but authored `<Show>` callbacks inside generated wrappers are found by span. |
| `this` prefilter: `source[root.span].contains("this")` (`crates/solid_plan/src/build.rs:280-283`); `function_body: source[span].contains('{')` (`build.rs:1021`) | The root's text is its span | A generated root reads `""`: an authored `this` inside a `@for` callback is never captured. |
| Coverage pragma anchors: `pragma_comments(source, container.span)` (`crates/solid_plan/src/coverage.rs`) | The container's text is its span | A generated container reads `""`, which agrees with legacy (its pragma anchor reads spans too). Harmless. |
| Static markers, `Module::is_marked(position)` (`crates/solid_syntax/src/lib.rs:34-48`) | Comments are found before `position` | For a generated container legacy scans `source[0..expr.start]` (`leading_comment_is`). The rebuild looks at the comment run right before the expression. They should agree, as with `@if (/*@static*/ c)`. **Unverified: probe it.** |
| `--facts` (`crates/solid_diff/src/facts.rs:107-118, 196`) | Legacy's trace spans (taken after `clear_generated_spans`) join the rebuild's `SpanIndex` | Without maps every legacy question is at `(0,0)`, so there is no join; that is why TSRX is filtered out (`facts.rs:123`). With maps, questions about authored nodes join and those about generated nodes are at `(0,0)`. |
| Source maps | `kernel::print` maps non-empty spans | Correct only if generated nodes keep legacy's empty or non-empty choice exactly (§2.2). |

The consequence is that zeroed spans cannot be **reproduced** in the rebuild. Doing so would
mean faking spans, which is a compatibility layer. Giving generated nodes covering spans does
not work either: it fixes the indexes but changes the maps and `loc`. The fix belongs in the
rebuild's indexes. **Make the traversal's pruning, the root keys, the splice prefilter and the
SSR callback lookup independent of spans**: use a set of "ancestors of a pending root" computed
from `oxc_semantic`'s parent links, keyed by `NodeId`, and `RootKey` instead of `(start, end)`.
Guard the two `source[span]` prefilters with a fallback for empty spans. This changes no JSX
output, so the corpus shows zero moves, but it touches the hot path and must be measured
against `main` (`benches/compile.rs`, CodSpeed). The span index is there precisely because
"most code holds no root at all" (`order.rs:541`).

A second point follows: DESIGN's `TsrxTable` "keyed by NodeId" (DESIGN.md:146, 151-153)
cannot be filled by `syntax`, because NodeIds exist only after analysis. It is also not needed.
Legacy's JSX transform knows nothing TSRX-specific beyond spans, so with the spans right the
only TSRX data downstream is the stylesheet. `Module` needs only
`tsrx: Option<Stylesheet { css, css_hash }>`.

## 5. Design options

The constraints are: byte identity or `Unsupported`; no compatibility layer; parse once and
print once; NodeIds after `SemanticBuilder`.

### (a) FlatTape → oxc 0.160 deserializer (DESIGN.md's current step 6)

- **Crates.** `solid_syntax::tsrx` (feature `tsrx`) depends on `tsrx_parser_engine` and
  `tsrx_tape_schema`. It walks the tape and builds every ESTree/TS-ESTree record with
  `AstBuilder`, with real authored spans.
- **Reuses.** The engine, `tape.rs`, `semantic.rs` and `style_projection.rs` (all tape-keyed),
  and the style engine.
- **Cost.** A complete ESTree+TS-ESTree → oxc deserializer. Tape scalars are JSON spellings,
  and literals, templates, regexps, numbers' `raw`, directives, TS types and comment attachment
  must all match what oxc 0.160 itself produces. I estimate several thousand lines
  (**unverified**). Nothing like it exists in Rust today: oxc ships only the oxc → ESTree
  direction.
- **Risks.** Every divergence from oxc 0.160's own parse of the same leaf is an output
  difference, because legacy's leaves **are** oxc 0.160 parses. That covers raw strings,
  parenthesis aliasing, `attached_to`, and optional or chain shapes. It is still two parses (the
  engine runs oxc 0.140 inside), plus tape construction and deserialization. DESIGN.md:624
  already lists it as "unproven, needs a spike".
- **No compatibility layer?** Passes: it is a genuine frontend.

### (b) Lower TSRX into the plan directly

- **Crates.** `solid_plan` gains TSRX variants (a `Control` plan node, or similar). All three
  emitters match them (`#![deny(wildcard_enum_match_arm)]`), and `traverse` learns their shapes.
- **Reuses.** The semantic IR. The JS leaves still need an oxc tree, so this option also needs
  (a) or (c).
- **Cost.** Very high. Legacy gets a lot for free by putting generated Solid JSX into the tree:
  `lower_show` of the generated `<Show>`, built-in imports, `TAKEN_NAMES` that include `Show`
  and `_e`, numbering along the IIFE shapes, and the `this` capture. Every one of those would
  have to be re-derived per emitter.
- **Risks.** Byte identity becomes a second implementation of the JSX lowering for generated
  shapes. It also contradicts DESIGN's goal "A new syntax frontend lowers into the same tree, and
  every pass works on it".
- **No compatibility layer?** Not a layer, but duplicated logic. Rejected.

### (c) Scaffold lowering in `solid_syntax` (recommended)

Port what legacy actually does, restructured.

- **Crates.**
  - `solid_syntax::tsrx` (feature `tsrx`), the only reader of source bytes. It depends on
    `tsrx_parser_engine` (validation, diagnostics, tape), `tsrx_syntax` (scaffold) and
    oxc 0.160 (already there).
  - A new leaf crate `solid_style` (no dependencies; §6).
  - `solid_compile` gains `tsrx` and routes on it.
  - `Output` gains `css`/`css_hash`.
- **Pipeline.**
  1. Run the engine. On failure, return its diagnostic with legacy's exact formatting.
  2. Build `semantic` (moved from legacy) and `style_projection` (moved).
  3. Scan and project with `tsrx_syntax`.
  4. Parse once with oxc 0.160.
  5. One `VisitMut` that rebases spans and unwraps parentheses, then one replacement pass that
     builds the generated JSX **in place**. It *moves* authored leaves instead of cloning them
     by span search. The style actions run in the same pass.
  6. Retain the comments as `finish` does.
  7. `Module { program, tsrx: Some(Stylesheet) }`.

  Generated nodes get exactly the spans legacy ends up with in map mode: `SPAN` where legacy's
  empty spans become `(0,0)`, and the authored spans of §2.2's list. Authored nodes keep real
  spans **in both map modes**.
- **Reuses.** The engine, `tsrx_syntax`, the IR and style planning (moved, not copied), and
  the `AstBuilder` calls of `Lowerer` (the shapes are the contract).
- **Cost.** It moves about 2,700 lines (tape, semantic, style projection and parse glue) and
  rewrites about 1,500 for the lowering (legacy's `leaf.rs` + `lower.rs` are about 2,250
  without tests, and its finders disappear). It also needs the span-independent traversal of
  §4 and the `Output.css` plumbing.
- **Risks.**
  - Two parses remain: the engine inside, and the scaffold. Legacy does the same, so there is
    no regression against legacy's `tsrx_dom` bench, and removing the O(n·m) leaf finders
    should make it faster (**unverified**).
  - It depends on the tsrx project's scaffold marker protocol (`parser_marker_prefix`,
    `W/S/D/A/Z/C/H` markers, `ControlContext`) at a pinned revision.
  - The fuzzy anchors and the text heuristic (Q15) must be ported verbatim.
- **No compatibility layer?** Passes. It is the rebuild's own frontend building the tree legacy
  builds, and nothing calls legacy. It does **not** reproduce the non-map span clearing
  (Q5-Q9), which is refused instead (§8).

### (c2) A later refinement of (c): drop the engine from the success path

`tsrx_syntax`'s `Overlay` (control nodes, clauses with roles, `ForHeader { left, right, index,
key }`, dynamic tags, style and script blocks, shorthand attributes, lazy patterns:
`tsrx_syntax/src/model.rs:231-289`) together with the scaffold tree carries what the IR needs.
That would give one parse with no oxc 0.140 on the compile path. The risk is acceptance and
diagnostic parity: the engine does extra grammar validation (rejections, recovery) and renders
its own messages. Do it only after (c) is green, as a measured performance change, with the
engine kept on the error path and `solid_diff` probes proving that both accept the same set.

**Recommendation: (c)**, with §4's span-independent indexes, the refusals of §8, and (c2) left as
an optional performance follow-up. Option (c) is the only one where byte identity comes from
the **same tree**, not from re-deriving outcomes. It needs no ESTree deserializer, and it
satisfies DESIGN's "a new frontend lowers into the same tree". DESIGN.md's step 6 text and the
`TsrxTable` sketch should be updated to match: the engine's tape drives semantics, the leaves
come from one oxc 0.160 scaffold parse, and no NodeId-keyed table is needed.

## 6. Size of legacy's TSRX code

Lines from `wc -l`, with test modules excluded in parentheses.

| Part | Files | Lines | Shareable as a leaf? |
| --- | --- | --- | --- |
| Parser (third-party) | `tsrx_parser_engine`, `tsrx_syntax`, `tsrx_tape_schema`, `oxc_adapter` | 19,544 + 13,471 + 7,124 + 6,862 | Already external crates; keep using them. |
| Parser glue | `tsrx/mod.rs`, `tsrx/tape.rs` | 346 (309) + 206 | Moves with the frontend. |
| Semantic IR | `tsrx/semantic.rs` | 1,261 (1,010) | Moves with the frontend. It is shared by compile and typecheck. |
| Tree building | `tsrx/leaf.rs`, `tsrx/lower.rs` (non-style part), `tsrx/spans.rs` | 695 (396) + about 1,320 + 38 | Rewritten as (c); `spans.rs` is deleted. |
| CSS planning (frontend side) | `tsrx/style_projection.rs`, the style part of `lower.rs` (800-1113, 1149-1352) | 786 (757) + about 530 | Moves with the frontend. |
| CSS engine | `style/{mod,parser,analysis,render,hash}.rs` + `style/tests.rs` | about 2,020 + 343 | **Yes: `solid_style`.** No dependencies; already `pub` and frontend-neutral by its own doc (`style/mod.rs:1-8`). |
| Typecheck projection | `tsrx/project.rs`, `source_map.rs`, `tooling.rs`, `names.rs` | 1,164 + 415 (313) + 265 + 42 | Must move before legacy is deleted. It is a separate product (its own export and output), so a `solid_tsrx_typecheck` crate on top of the frontend's IR is a move, not a layer. |
| Total legacy-owned | `tsrx/` + `style/` | 7,088 + 2,374 | |

**What can be shared rather than copied without becoming a compatibility layer:**

- **`solid_style`** is the scoped-CSS engine. Move it out of `solid_legacy` and have legacy
  re-export it (`pub use solid_style as style;`). The dependency then points the right way
  (legacy → leaf), the output is the same by construction, and `tests/style_engine.rs` keeps
  passing. This touches legacy's module list. The commit `253ea0f55` rationale says "legacy must
  not change", so the user should approve this. The alternative is a temporary copy until
  legacy is deleted.
- The **tsrx_\*** crates are shared by depending on them; they already are leaf crates.
- **Nothing in `tsrx/` itself should be shared with legacy.** Its types borrow the tape and
  return legacy's `CompileError`/`AstBuilder`. Sharing it would put a legacy-shaped interface
  into the rebuild. Move these modules into `solid_syntax::tsrx` and leave legacy's copies
  untouched until deletion.

## 7. Byte-identity risks, by effort (least first)

1. **`css`/`cssHash` plumbing (Q1-Q2, Q17).** Add the fields to `Output` and `to_napi`; return
   `Some("")` for TSRX and `None` for JSX; handle the gate path; use `"input.tsrx"` as the
   fallback.
2. **Error messages (Q16).** Reuse the engine diagnostics and `line_column` verbatim. Keep the
   `{:?}` formats of third-party errors: a dependency bump can change them, so pin.
3. **UTF-16 route and non-ASCII offsets** (`mod.rs:200-235`). Port verbatim; `unicodeSpans`
   covers it.
4. **The spans of generated nodes (§2.2).** Each `AstBuilder` call must keep its span argument
   (`SPAN`, an authored span, or an authored-empty span that becomes `SPAN`). Also,
   `GeneratedSpanClearer` zeroes *authored* empty spans too; find whether any exist
   (**unverified**).
5. **Parenthesis normalization and its aliases**, plus comment retention and `attached_to`
   rebasing (`leaf.rs:93-112, 284-303`). Codegen prints by `attached_to`.
6. **The tree shape (Q11-Q14)**: IIFEs, fragments, `keyed`, `fallback` ordering, `_e`, `JSXText`
   literals. This is where numbering and templates come from.
7. **Style planning and lowering (Q3-Q4)**: owners, boundaries, `abs_diff <= 2` owner matching,
   class injection forms, ref setups, `_tsrx_style_ref_N`. The corpus has no coverage, so
   probes are needed first.
8. **Heuristics (Q15)**: the text re-anchoring, `remove_near`, synthetic semicolons
   (`leaf.rs:177-204`). Port them verbatim in named places, or refuse when an exact match
   fails.
9. **Span-independent traversal (§4).** Output-neutral for JSX, but on the hot path; needs a
   CodSpeed comparison.
10. **Legacy's span-keyed collisions on generated nodes (Q9 and similar).** Q9 is verified.
    Legacy has other `span.start`-keyed sets that could collide the same way:
    `module_capture_iifes` (`shared/transform.rs:744-748`); SSR `sites`, `transparent` and
    `commented` (`ssr/transform.rs:1136`, `ssr/props.rs:179, 192, 744, 791`); and `hole_name`
    `loc` (`dom/children.rs:349, 391`). Each would need its collision condition detected and
    refused. **Unverified** beyond Q9.
11. **Non-map span clearing (Q5-Q8).** This affects every dev task (21 inputs) and every
    commented file. It cannot be reproduced without a compatibility layer, so either refuse it
    or change legacy first.

## 8. Proposed slices

Every slice ends with the corpus at zero moves (no ledger file is TSRX) and with `solid_diff`
showing no new differences on the TSRX inputs it unlocks.

**S0: gates (no TSRX compiled yet).** Done on `rebuild-lane2-gates`: `.tsrx` probes classify
as `Tsrx`, 39 `tsrx-*.tsrx` probes cover the list below (all refused, 0 differences, checked by
`tsrx_probes_are_tsrx_and_refused`), and `solid_compile::Output` carries `css:
Option<Stylesheet>` to `TransformResult.css`/`cssHash`. `solid_style` is not done (it needs
approval).

- Fix probe classification. `probes()` marks anything ending in `x` as `InputKind::Jsx`
  (`crates/solid_diff/src/inputs.rs:107-112`), so a `.tsrx` probe today would skip
  `tsrx-projection` and get `source-names/*`. Make `.tsrx` mean `Tsrx`.
- Add the probes listed below.
- Optionally run `--facts` on TSRX with `sourceMap: true`, so questions about authored nodes
  join.
- `Output.css`/`css_hash`.
- `solid_style` (with approval, §6).

**S1: span-independent traversal (§4).** It changes no output; it is a measured hot-path change.
Done: `solid_semantic::Extents` (recorded by the JSX classification pass, which already visits
every node: for each node outside JSX's own structure whose subtree holds JSX, the last node id
holding JSX in its subtree, pre-order ids making a subtree a range; a sorted vector) replaces the
span index;
`pending_roots` is keyed `(Root::jsx, kind)`; a root's pending count (itself and the roots it
holds, from `Root::parent`) answers for JSX nodes; the DOM splice prefilter and SSR's callback
bodies go by node; the `this` and function-body prefilters read an empty span as holding
anything. Not done here: the span-keyed sets that mirror legacy's own (SSR `hoistProps` sites,
`transparent`, `commented`), which are legacy's collisions to detect (§7 item 10), and the
coverage pragma (harmless, as above). `solid_compile::transform_module` takes a parsed module, so
the TSRX frontend can hand its tree to the same pipeline; `tests/spans.rs` compiles a module with
every span cleared to the same code in DOM, SSR (without `hoistProps`), universal and dynamic
output. Speed, best of 15 alternating against the dynamic-mode commit (`2d729e2c1`), on the
corpus: within 1% in DOM, SSR and universal (the commit message has the numbers).

**Decisions (made by the user, applied from S3 on).**

- The CSS engine moves once into a new shared leaf crate, `solid_style`, which legacy and the
  rebuild both use: no copy and no compatibility layer (§6).
- TSRX compiled without source maps stays refused (it falls back to legacy) until the cutover;
  the comment placement change it implies lands then, as an intended ledger change (S5 option
  (i) until the cutover, then the output change of (ii)).

**S2: frontend, error path only.** The engine, the semantic IR and the message formatting. A
module whose frontend fails returns legacy's exact message; any successful TSRX parse is still
`Unsupported`. This unlocks the 4 error inputs (`dom/lazyDestructuring`, `dom/lazyScopes`,
`ssr/lazyDestructuring`, `ssr/lazyScopes`) in every ported task, plus the parse and semantic
error probes.

Done. Decided first: the frontend code moves, as `solid_style` will. The engine call and its
diagnostics, the tape walker and the semantic IR moved once into the leaf crate `solid_tsrx`,
which legacy imports (its outputs checked unchanged against a snapshot of every task). The
rebuild's `solid_syntax::tsrx::check` (feature `tsrx`) ran the engine and the IR before
anything else, as legacy does, and returned legacy's message on failure; a module both accept was
still `Unsupported`. (The cutover removed `check`: legacy runs the engine on every module the
rebuild refuses, so the check only parsed it twice. With a source map the rebuild's own frontend
reports these errors.) That unlocks the 4 lazy inputs and the parse and semantic error probes in
every ported task. Errors raised later (style planning, the transform under a TSRX tree) stay
legacy's. `<style>` will be refused in S3 until `solid_style` lands (another lane moves it).

**S3: control flow (option (c) without templates or styles).** Code blocks, `@if` chains,
`@for`, `@switch` and `@try`. It refuses:

- dynamic tags, shorthand attributes, raw scripts and `<style>`;
- when there is no source map: any comment in the module, `sourceNames.locations`, and any
  error raised by the transform (legacy reports `(1:1)`);
- in any mode: a generated built-in tag that resolves to a binding (Q9).

In the ported tasks (`jsx/dom`, `dom-hydratable`, `dom-hydratable-dev`, `ssr`, `dom/*`, `ssr/*`)
this unlocks the 30 compiling inputs without dynamic tags or shorthand. `lexicalTraps` is
unlocked only in the map tasks (`dom/source-map`, `ssr/source-map`,
`ssr/hoist-props-off/source-map`), and the dev tasks only for inputs with nothing to locate.
The inputs are: codeBlocks, conditionalChain, conditionals (×3 suites), directChildCodeBlock,
forKeyed (×2), forLoop (×2), guardReturn, keyedAccessorEdges, lazyShadowing, multiSibling,
nestedControlFlow (×2), rawContent (×2; `innerHTML`/`textContent` only, no raw script),
simpleElement, switchCase (×3), tryCatchPending (×3), tryShapeMatrix, typedProps, unicodeSpans,
runtime/dom, runtime/ssr, and lexicalTraps in the map tasks.

Done, with source maps only (the user's decision above). Legacy's lowering moved instead of
being ported: `leaf.rs` (the scaffold parse, the leaf map, the parenthesis normalizer and the
leaf finders), `spans.rs`, and the control-flow part of `lower.rs` (`Lowerer`, the scaffold
replacer, the code-block finalizer and the text sanitizer) now live in `solid_tsrx` as
`leaf`, `spans` and `lower`; legacy imports them and keeps its template and style passes between
the shared steps (its outcomes checked unchanged against a snapshot of every task). The rebuild
runs the engine once and parses the scaffold once (the engine's own projection and oxc 0.140
parse are internal to it); its leaf lookups are still legacy's span searches, cloned. It
refuses: TSRX without a source map (before the frontend runs, since the cutover), any template
site (dynamic tag, shorthand attribute, raw script, `<style>`), and Q9 conservatively (a
built-in tag at offset 0 whose name the module binds anywhere, which also refuses the Q10
import case). One rebuild prefilter needed the TSRX case: `lowerShow`'s "is `Show` spelled in
the source" (`solid_semantic::show`), now also true for a TSRX tree. Coverage with a source map
(`dom`, `ssr`, `ssr-hydratable`, `ssr/hoist-props-off`, `dynamic` source-map tasks): 43 inputs
with templates and 15 frontend or transform errors of the 77 TSRX inputs; `universal/source-map`
45 and 13. Not covered: 12 style probes, 3 dynamic-tag inputs, `propShorthand`,
`tsrx-script-raw`, and the two shadowing probes.

**S4: template sites.** Dynamic tags (`Dynamic`/`component`, the anchorer) and shorthand
attributes. This unlocks `dom/dynamicTags`, `universal/dynamicTags` and `dom/propShorthand`.

Done, with raw scripts too: the template scaffold replacer and the `Dynamic` anchorer moved into
`solid_tsrx::lower` (`replace_template_sites`, `anchor_dynamic_elements`), and legacy imports
them. A generated `Dynamic` takes its tag's generated span, so in SSR with `hoistProps` several
generated components share the props site at offset 0, which legacy keys by span start (§7
item 10, now verified: `dom/dynamicTags` moved its getter's temp). The rebuild's SSR registry
now records when two components built differently (root or setup refs) share a span start, and
refuses the module when it writes a getter ("SSR hoisted props of components sharing a span
start"). That is conservative: it also refuses 12 TSRX inputs that compiled in S3. Coverage with
a source map: 48 inputs with templates in the DOM and dynamic map tasks (50 universal), 36 in
the two SSR map tasks with `hoistProps`, 48 with it off; refused are the 12 style probes and the
two shadowing probes.

**S5: dropping the non-map refusals.** This needs a decision.

- (i) Keep the refusals. Dev and commented files then stay on legacy until legacy is deleted,
  and at deletion their output changes anyway.
- (ii) Recommended, pending user approval because it changes shipped output: make one
  intended legacy output change in its own commit. Delete `AllSpanClearer`, so TSRX keeps its
  spans without source maps. Non-map TSRX output then equals map-mode output: comments printed,
  `@static` honored, real `loc` and error positions.

Option (ii) unlocks every dev task for the 21 inputs that differ, and `lexicalTraps` in the
non-map tasks. Babel parity verdicts should not move (the harness normalizes comments), but that
needs checking for `loc`.

Decided: (i). TSRX without source maps stays refused until the cutover (DESIGN.md, step 6).

**S6: scoped styles and raw scripts.** Covered by probes only, because the corpus has none.

Done (raw scripts already in S4). `style_projection` moved into `solid_tsrx`, and with it the
rest of legacy's lowering (the style scaffold pass, the ref setups and the style owners):
`solid_tsrx::lower::frontend` runs the engine, the semantic IR, the style plan and the lowering,
and legacy's `run_compiler_frontend` now only calls it, so the two cannot drift. Legacy's
`tsrx/project.rs` (the typecheck projection) imports the style plan from there. The rebuild
reports the frontend's stylesheet and scope hash as the output's `css` (on the
`requireImportSource` skip too, as legacy does). Coverage with a source map: 56 inputs with
templates in the DOM and dynamic map tasks (58 universal), 43 in the two SSR map tasks with
`hoistProps`, 56 with it off; refused are the two shadowing probes, and in the SSR hoisting
tasks 13 inputs for components sharing a span start (`tsrx-style-control` among them).

Then (`rebuild-12-converge`) the guard was made exact: the SSR registry keys each component's
site by the props objects it wrote (their arena address), not by span start, so components at
offset 0 keep their own roots and setup refs. Legacy plans each object by its own span, so it
never mixed them; the mixing was the rebuild's. The span-start set stays as legacy's candidate
set, and an unregistered candidate with a getter at a start two different components share is
refused. The 13 inputs compile, byte-identical: 56 inputs with templates in all six map tasks
but universal (58); refused are only the two shadowing probes (legacy's bug, issue draft 09).

**S7: typecheck projection moved; then universal and dynamic.** The move is done
(`rebuild-12-converge`): legacy's `tsrx/project.rs` and `run_tooling_frontend` are
`solid_tsrx_typecheck::project_tsrx_for_typecheck`, which the napi host calls; legacy's function
of that name wraps it, and `tsrx-projection` outcomes did not move. Universal and dynamic are
compiled already (see S3 to S6). After step 5 ports universal and
dynamic, the TSRX inputs follow automatically, because the tree is mode-neutral. This unlocks
`tsrx-projection` (38 inputs), then `jsx/universal`, `jsx/dynamic` and `universal/source-map`.
Then `crates/solid_legacy` is deleted.

**Probes to add** (`crates/solid_diff/probes/tsrx-*.tsrx`, after the S0 classification fix).
Seed them from `compiler.rs:785-1000`, `tests/tsrx_frontend.rs`,
`__tests__/tsrx-{style-parity,source-comments,code-block-parity,for-semantics,accessor-binding-parity}.test.js`
and the snippets in this document.

- **Styles:**
  - a block style with used, unused and element selectors, a `class` string, a `class`
    expression, a missing `class`, a component and a dynamic tag;
  - a style `ref` in every form (direct, member, callback, call, array, `{ current }`);
  - an expression-position `<style>`;
  - styles owned by control flow;
  - `@for` and `@pending` boundaries;
  - two styles in one owner (error);
  - `:global` (valid and invalid);
  - `@keyframes`;
  - a non-ASCII prefix before `<style>` (UTF-16 column in the hash);
  - CRLF CSS.
- **Raw `<script>`** with `<` and braces.
- **Comments:** a license, `@__PURE__`, comments on keys and setup, a leading-file comment
  (attached at 0).
- **Static markers:** `{/*@static*/ x}`, an attribute marker, and `@if (/*@static*/ c)`.
- **Shadowing (Q9):** a local `For` in one function and `@if`/`@switch` in another; an imported
  `Show` with `@if` (Q10).
- **`this`** inside `@for`/`@if` bodies, in a class method and in an arrow (§4 prefilter).
- **Nested roots under generated wrappers:** JSX in an `@if` test, an `@for` iterable, a key, a
  `@case` test, and in code-block setup (§4 containment).
- **Parenthesized** tests and keys (`((a))`, comments inside the parentheses).
- **Semicolonless setup** before markup (synthetic statement ends).
- **`@catch`** without a binding, next to a user binding `_e`; `@catch (err, reset)`.
- **Transform errors** (removed `classList`, invalid markup) under `@if`, with and without a map.
- **`requireImportSource`** with a `<style>` (the gate returns the source and `css`).
- **Text renders:** bare text inside a block, whitespace-only text, and text next to elements.
- **Parse errors**, one per file: an unterminated regexp, an unclosed `@if`, a `return` in
  `@if`, `break` in `@for`, a missing render, a non-ASCII prefix (UTF-16 route).

## Notes found on the way

- `DESIGN.md` describes `tests/structure.rs` (crate rows, the `analyze` rule). No such file
  exists in `packages/compiler/tests` or `crates/*/tests` on this branch.
- `DESIGN.md:151-153` says "no per-leaf text projection and no reparse". Legacy has no per-leaf
  projection either: it does one whole-file scaffold projection and one reparse. The reparse is
  relative to the engine's internal oxc 0.140 parse.
