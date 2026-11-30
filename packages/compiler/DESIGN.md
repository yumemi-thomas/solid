# Compiler rebuild: design note

Status: draft for discussion. Nothing here is built yet except the gates (`corpus/`,
`benches/`).

## Goal

Rebuild `@solidjs/compiler` with the features it has today, so that adding a feature touches one
place instead of three. Concretely:

- A new JSX attribute kind, child kind or built-in is one plan variant. The compiler refuses to
  build until every output mode handles it.
- A new whole-file pass is one `Pass` implementation. It runs in every host without new napi
  exports, parses or Vite wiring.
- A new syntax frontend lowers into the same tree, and every pass works on it.
- A new warning is one `Diagnostic`.

Non-goals: bundling, minifying, type checking, linting, and matching `@solidjs/babel-plugin`.
Babel parity is not a constraint on this design. The native compiler's own output is the
contract (see below), and the Babel plugin can follow it or be retired later.

## The contract

The corpus ledger (`corpus/`) records today's native output for 3,566 real-world files and
13 tasks. The rebuild is held to it:

1. While a component is being rebuilt, its output must hash to what the ledger holds. The old
   code stays in the tree as the oracle until the new code matches it.
2. An intended output change is its own commit: one kind of change (for example "templates are
   declared in source order"), applied with `corpus.mjs run --update`, with the ledger diff
   showing every file it touched. Behavior changes never ride along with a refactor.
3. The CodSpeed benchmarks (`benches/compile.rs`) may not regress against `main`.

## Crates

One Cargo workspace under `packages/compiler/crates/`. A crate may depend only on crates in rows
above it in this table, never on a sibling in its own row. `tests/structure.rs` checks this with
`cargo metadata`.

| Crate                                                      | Knows                                        | Depends on                     |
| ---------------------------------------------------------- | -------------------------------------------- | ------------------------------ |
| `solid_kernel`                                             | documents, spans, diagnostics, names, output | oxc_span, oxc_allocator        |
| `solid_html`                                               | HTML: elements, stateful properties, escaping, markup validation | kernel, html5ever |
| `solid_tsrx`                                               | the TSRX engine call and diagnostics, tape walker, semantic IR, the scaffold lowering to an oxc tree (shared with legacy) | tsrx_parser_engine, tsrx_tape_schema, tsrx_syntax, oxc |
| `solid_style`                                              | scoped CSS: parse, scope, hash a `<style>` block | nothing                    |
| `solid_syntax`                                             | parsing TSX/JSX and TSRX into one tree       | kernel, oxc*parser, tsrx*\*    |
| `solid_tsrx_typecheck`                                     | TSRX's typecheck projection: projected TSX to the virtual TSX type checkers read, and its maps | kernel, syntax, oxc_codegen, oxc_semantic, oxc_sourcemap |
| `solid_semantic`                                           | facts about the untouched tree               | kernel, syntax, oxc_semantic   |
| `solid_plan`                                               | the mode-neutral `RenderPlan`                | kernel, syntax, semantic       |
| `solid_emit_dom`, `solid_emit_ssr`                         | the client modes (DOM and universal), SSR    | kernel, syntax, semantic, plan |
| `solid_passes`                                             | lazy, refresh, server functions, DCE, jsx    | everything above               |
| `solid_compile`                                            | the pipeline and its options                 | everything above               |
| `solid_node`, `solid_wasm`, `solid_dev`                    | hosts: decode options, call the pipeline     | compile                        |

`solid_html` holds what the plan and the string-writing emitters (DOM templates, SSR strings)
know about HTML without reading the tree: void, SVG and MathML elements and the template wrapper
they need, stateful DOM properties, text and attribute escaping, Babel's special case for
stateful properties and the attribute dedupe after it (generic over each mode's attribute type,
`NamedAttribute`), and the `validate` port of `isInvalidMarkup` with its compile error. Moving
them out of `solid_emit_dom` is what lets `solid_emit_ssr` use them without depending on a
sibling.

`solid_style` is TSRX's scoped-CSS engine, moved out of legacy unchanged: a frontend describes the
elements a `<style>` block governs (`Element`, with caller-owned ids) and gets back the scoped
stylesheet, its `tsrx-` hash, the sorted class map and the elements to annotate. It reads no tree,
so legacy (as `solid_legacy::style`) and the rebuild's TSRX lowering call the same code.

`solid_tsrx_typecheck` is `projectTsrxForTypecheck`, a separate product from `transform`. Its
front half (`project.rs`, moved from legacy) runs `solid_tsrx`'s engine (recovering what tooling
tolerates), semantic IR and style plan and projects the authored TSRX to TSX, recording the
authored ranges it copies in a `ProjectionMap`; the back half renames the generated Solid helpers
to `__tsrx_*` imports, prints once, and composes the source map and the exact mappings back to
the TSRX; `utf16::to_utf16` converts the offsets for the napi host (`src/typecheck.rs`, which
calls the crate directly). Legacy's `project_tsrx_for_typecheck` only wraps it.

Universal output is the `universal` module of `solid_emit_dom`, not a crate of its own: its
components, fragments, holes and conditions, `<Show>` ternaries, refs, `Sources`, shapes and the
splicer are the DOM's byte for byte, so the module calls them inside the crate (no mirrored code,
no cross-crate call on the DOM path) and keeps one lowering state, which dynamic mode needs to
route each element to either layout in one traversal.

The published npm package keeps its name and its exports; `solid_node` builds the same
`.node` binary that `solidjs-compiler` builds today.

## The pipeline

```text
source ─▶ parse ─▶ analyze ─▶ plan ─▶ passes (in order, one tree) ─▶ print ─▶ Output
          syntax   semantic   plan    passes                         kernel
          └──────── read-only ────────┘└──────── changes the tree ──┘
```

Two phases, enforced by types:

1. **Analyze.** `analyze(&Module, &Needs) -> Facts` and `plan(&Module, &Facts) -> Plans` run once,
   on the untouched tree, before any change. They take `&Module` only. A pass that moves
   declarations (`refresh` hoists and wraps components) ends a stage: the JSX facts are
   positional, so the passes after it run on an analysis of the tree it left (one parse, two
   analyses, one print; `docs/feature-cost-proof.md`).
2. **Change.** Passes take `&mut Module` and `&Facts`. They never call `analyze`;
   `solid_passes` does not depend on the functions that build facts, only on the fact types
   (the structure test checks the `use` paths).

Facts and plans own their data. They refer to the tree by `NodeId` and `SymbolId`, never by
reference, so Rust refuses any fact that borrows the tree while a pass changes it. Every node
the parser produces gets its `NodeId` from `oxc_semantic`; nodes that passes create later have
no facts about them, by design.

```rust
pub fn compile(source: &str, options: &CompileOptions) -> Output {
    let allocator = Allocator::default();
    let document = Document::new(source, &options.filename);
    let mut diagnostics = Diagnostics::default();

    let Some(mut module) = syntax::parse(&allocator, &document, &mut diagnostics) else {
        return Output::failed(diagnostics);
    };
    let passes = options.passes();                       // e.g. [Lazy, Refresh, Jsx]
    let needs = passes.iter().fold(Needs::empty(), |n, p| n | p.needs());
    let facts = semantic::analyze(&module, needs, &mut diagnostics);
    let plans = needs.contains(Needs::PLANS).then(|| plan::build(&module, &facts, &mut diagnostics));

    let mut cx = PassCx::new(&allocator, &document, &facts, plans.as_ref(), &mut diagnostics);
    for pass in &passes {
        pass.run(&mut module, &mut cx);
        if cx.diagnostics.has_errors() { break; }
    }
    kernel::print(&module, cx.finish(), options)          // one codegen, one source map
}
```

## Kernel

```rust
pub struct Document<'s> { pub source: &'s str, pub path: String, lines: LineIndex }

pub struct Diagnostic {
    pub code: &'static str,          // "solid/removed-classlist", stable, documented
    pub severity: Severity,          // Error | Warning
    pub span: Span,
    pub message: String,
    pub notes: Vec<(Span, String)>,
}

/// One allocator for generated names. Today names are invented in four places
/// (dom/ids.rs, universal/helpers.rs, ssr/props.rs, refresh/transform.rs).
pub struct Names<'t> { taken: &'t dyn Fn(&str) -> bool, counters: FxHashMap<String, u32>, .. }
impl Names<'_> { pub fn fresh(&mut self, base: &str) -> String; }   // base, base2, base3...

/// Helper imports requested by any pass; printed once, deduplicated, in a stable order.
pub struct Imports { by_module: IndexMap<CompactStr, IndexMap<CompactStr, CompactStr>> }

pub struct Output {
    pub code: String, pub map: Option<SourceMap>, pub css: Option<Css>,
    pub server_functions: Vec<ServerFunction>, pub diagnostics: Vec<Diagnostic>,
}
```

`Names` asks a pass-chosen predicate whether the module spells a candidate, so a generated name
can never shadow user code: the refresh pass uses `Scoping` (bindings, unresolved references,
labels), the JSX pass the `TAKEN_NAMES` fact (legacy's set: every binding and reference name). `Imports` replaces each transform's
`prepend_helpers`.

## Syntax

```rust
pub struct Module<'a> {
    pub program: Program<'a>,
    pub source_type: SourceType,
    pub comments: &'a [Comment],             // /*@static*/ markers come from here, not raw bytes
    pub tsrx: Option<TsrxTable>,             // TSRX-only metadata, keyed by NodeId
}
```

- TSX/JSX: `oxc_parser`, as today.
- TSRX (as built, slice S6; `solid_syntax::tsrx`, feature `tsrx`): the engine validates the
  module once and its `FlatTape` becomes the semantic IR; the parser's legal-TSX scaffold is
  parsed once with oxc 0.160 and becomes the tree, each control-flow construct, template site
  and scoped-style scaffold replaced by the Solid JSX legacy builds. That lowering is legacy's,
  moved whole into `solid_tsrx::lower` (legacy calls it). Authored nodes keep authored spans;
  generated ones get legacy's map-mode spans (empty ones `(0, 0)`). No NodeId-keyed table is
  needed: `Module::is_tsrx` is the only TSRX fact downstream (the `input.tsrx` map name and
  `<Show>` elements the source does not spell); the stylesheet comes back beside the tree.
- `syntax` is the only crate that reads source bytes.

## Facts

```rust
pub struct Needs(u32);                       // one bit per fact, OR-ed across the passes
impl Needs {
    const SCOPING = 1; const JSX = 2; const LAZY = 4; const REFRESH = 8;
    const SERVER = 16; const SOURCE_NAMES = 32; const DCE = 64;
    const STATIC_VALUES = 256;               // the binding visible at a JSX reference, per mode
    const TAKEN_NAMES = 512;                 // every name the module spells (generated names avoid them)
    const BUILTIN_SHADOWING = 1024;          // whether a built-in tag names a binding
    const PLANS = 2048;                      // the render plans, built after analysis
}

pub struct Facts {
    pub scoping: Scoping,                    // oxc_semantic, built once
    imports: Option<SolidImports>,           // built-ins, module names, renderer routing
    jsx: Option<JsxFacts>,                   // static/dynamic per expression, static values
    components: Option<ComponentFacts>,      // component identity and signatures (refresh)
    server: Option<ServerFacts>,             // "use server" functions and their captures
    lazy: Option<LazySites>,                 // lazy(() => import()) calls
}
impl Facts {
    pub fn jsx(&self) -> &JsxFacts { self.jsx.as_ref().expect("pass did not declare Needs::JSX") }
    // one accessor per fact
}
```

Each fact is one module with one `compute` function. Facts may read other facts (`jsx` reads
`imports` and `scoping`); `analyze` computes them in dependency order. Adding a fact means
adding a flag, a field, a module and an accessor.

Node ids are final only after `analyze`: `oxc_semantic` renumbers what the parser assigned, so
nothing may record a `NodeId` before analysis.

**JSX classification** is computed bottom-up for every expression inside a JSX root in one
`Visit` pass (`enter_node`/`leave_node`), so a question is a hash lookup instead of a walk.
`solid-diff --facts` checks it against every question the legacy compiler asks while compiling
all inputs in seven modes: 258,511 questions about source nodes, 0 disagreements. The other
7,375 (2.8%) are about nodes legacy produced itself before classifying them, and the plan must
decide those:

| Questions | Rewritten before classification                                        | Decided by            |
| --------- | ---------------------------------------------------------------------- | --------------------- |
| ~6,950    | `<Show>` lowered to a ternary, fragment, call, `!` or array            | plan: Show lowering   |
| ~245      | constants inlined (`const c = "x"`, `-1`, `a + "/p"`, `f ? "a" : "b"`) | a static-value fact   |
| ~145      | attributes normalized (`textContent`, `prop:`, `<style>` templates)    | plan: attribute slots |
| 26        | fragment children as arrays, JSX text as strings                       | plan: children        |

The classification rules move here from `shared/classify.rs`; the hand-written scope stack in
`shared/bindings.rs` and the per-transform `push_var_scope` calls are replaced by `Scoping`.

**`<Show>` lowering** (as built) is a fact plus plan decisions, not a tree rewrite.
`solid_semantic::show` decides which `<Show>` elements legacy rewrites into
`when ? <>children</> : fallback` and in which form (a native element's or fragment's child
`{ternary}`, a component's sole child or an expression `<>{ternary}</>`), from the tags'
imports and the syntax around them. The plan writes the ternary as `PlanExpr::Show` (or
`FragmentChild::Show`), its consequent as the nested root `RootKey::ShowBody` planned from the
element's children, and classifies the ternary from its parts' contributions
(`solid_semantic::show::dynamics`, a nested fragment opaque); `solid-diff --facts` checks those
answers against what legacy asks about the nodes it built (6,765 questions, 0 disagreements).
The JSX facts use the same answer for a `<Show>` lowered in place: as `{ternary}` it
contributes what the ternary reads to the element or fragment holding it, which legacy
classifies after the rewrite.
The emitter builds the ternary from the moved `when` and `fallback` and the consequent root,
built from the same moved expressions. A callback child (`{u => <b>{u().name}</b>}`) lowers,
as legacy's `callback_lowerable` decides (a plain-read `when`: `const` signal and memo getters,
store members, literals and operators), to its body with each `u()` read as a copy of `when`:
the JSX facts classify each `u()` as its `when`, so everything above it answers as legacy's
rewritten body does; the body is the root `RootKey::ShowCallbackBody`; the builder moves the
callback out and builds the body from a `Sources` of its own that replaces each planned `u()`
by a copy of the moved `when` (keeping the call's node id) before its nested roots are spliced.
A bare read of the parameter that is a component prop's whole value (not `ref` or `children`,
not on a lowered `<Show>`) is written as legacy writes it, `() => { return when; }` spanned like
the read: a static prop, as the identifier is, so nothing the plan decides changes.
A `u()` that is a component prop's whole value is a static prop or a getter as its copy
classifies, whatever `when`'s shape. Refused: a `when` that folds, or reads a binding static
evaluation could fold (a constant value or flag, an unbound name a module constant may answer)
or one the callback declares again (its copies would fold, or read another binding, where the
body is lowered); a marked `when` or body (legacy reads the marker before the body as the
consequent's); a bare read of the parameter anywhere else; and a `u()` whose shape the plan
reads unless `when` is a getter call too.

## The render plan

The plan describes what a JSX root _means_, independent of output mode. It is built for every JSX
root, nested ones included, before anything changes. `docs/legacy-dom-inventory.md` lists every
decision the legacy DOM transform makes and where; the types below cover them.

```rust
pub struct Plans { pub roots: FxHashMap<RootKey, Root> }

/// Source roots, and the roots legacy synthesized before classifying (`<Show>` lowering).
pub enum RootKey { Jsx(NodeId), ShowBody { show: NodeId }, ShowCallbackBody { show: NodeId } }

pub struct Root {
    pub node: PlanNode,
    pub site: RootSite,                  // Expression | VarInit | Return | ClassField | …
    pub this_owner: RootKey,             // the root whose pre-pass replaces its `this`
    pub nested: Vec<RootKey>,            // roots inside this root's expressions, source order
}

pub enum PlanNode { Element(Element), Component(Component), Text(CompactStr), Insert(Insert),
                    Fragment(Fragment), Foreign(NodeId) }

pub struct Element {
    pub node: NodeId,
    pub tag: CompactStr,
    pub attrs: Vec<AttrSlot>,            // after normalization, in emission order
    pub spread: Option<Spread>,
    pub children: Vec<PlanNode>,
    pub children_source: ChildrenSource, // JSX | `children` attribute | textarea `value` | …
    pub flags: ElementFlags,             // void, xml wrapper, importNode, custom element, claim, …
}

pub enum AttrSlot {
    Inline { name: CompactStr, value: Option<CompactStr> },
    Write  { name: CompactStr, value: PlanExpr, kind: WriteKind, dynamic: bool },
    Event  { name: CompactStr, handler: Handler, delegated: bool },
    Ref(RefShape),
}

pub struct Component { pub node: NodeId, pub callee: Callee, pub label: String,
                       pub props: Vec<PropEntry>,          // source order: bare, text, value
                       pub children: Vec<ComponentChild> } // (static, getter, inline condition,
                                                           // inlined call), spread, ref
pub struct Fragment { pub span: Span, pub children: Vec<FragmentChild> }

pub struct Insert { pub value: PlanExpr, pub kind: InsertKind }  // Static | Dynamic{condition} | …

/// What an output expression comes from. A source expression may be used more than once
/// (`<Show>`'s `when`), so emitters clone as well as move.
pub enum PlanExpr { Source(ExprRef), Folded(StaticValue), Synth(Synth) }
pub struct ExprRef(pub NodeId);
```

The plan holds no oxc references and no output-mode decisions: no template strings, no walk
paths, no hydration markers, no names. Those belong to the emitters.

**Static values** are a fact, but not a position-free one. In legacy a binding folds into a
template only after its statement was processed, the DOM and SSR transforms process statements
in different orders, and a name with no visible binding falls back to the module's constant of
that name. The fact therefore answers "the static value visible at this reference, in this
mode", computed on the untouched tree. A nested root is lowered later than its source position,
possibly at the end of a list whose later statements were learned by then; its identifiers get
the source-order answer unless a binding of that name is learned later in such a list, which
answers `Unknown`. `solid_compile` asks for the DOM's timing (`CollectAt::StatementEnd`) or
SSR's (`StatementStart`), so plans differ per mode: parse and classification could be shared by
a client and a server compile of one file, static values and plans cannot. `solid-diff --facts`
checks the fact against every static value legacy reads at a source identifier inside JSX in the
DOM and SSR modes (recorded behind legacy's `trace` feature): 0 disagreements; a read the fact
answers `Unknown` (an identifier with no reference) is the internal compile error `solid/internal`.

**Object attribute values** (as built) are planned property by property (`ObjectValue`: each
key as the splitters read it, the value's compile-time evaluation, the literal Babel folds it
to, whether it reads something reactive or carries a static marker), and a `class` array of
strings ending in an object as `ClassArray`. The DOM emitter's attribute planning then runs
Babel's passes on that description, never on the tree: `inlineStyles: false` wrapping, static
style merging, `style:name` and `class:name` splitting, class arrays, class combination. The
builder moves the parts out of the object (`Sources::take_part`) and rebuilds what is left,
folded values replaced by literals. JSX inside an object value is refused, so the output
shape of a split object holds no root.

**`this` capture** (as built) follows Babel's `transformThis`. A root with no parent, or
with a non-arrow function between it and its parent, replaces every `this` its function owns
(in expressions and nested tags, its own tag aside): `Plans::this_sites` maps each such
`this` to that root, and the roots that replace any are `Plans::this_capturers`. Where
`_self$` is named and placed is the traversal's (`solid_plan::traverse` replays the function
parents, class methods included, and the pending capture): the emitter allocates the name when
a capturing root is lowered, before the root's own names, and `EmitOrder::captures` says where
each `const _self$ = this;` goes (a function's top, before a class method's statement, around a
root's value, or in a class field arrow). The builder writes each captured `this` as its name
as expressions are moved, and the `jsx` pass places the statements. Refused: a bare `this` as a
ref or handler value (legacy reads the `_self$` it wrote there as a binding).

**Children from attributes** (as built): without a spread, the last `children` attribute of
an element with no JSX children (a later `textContent` resets it; void elements keep none) is
planned as its one child (`ChildrenSource::ChildrenAttribute`) and never written. That is the
DOM's rule; the server renders the last child property instead, so the plan also keeps every
`children` attribute with a value in `attrs`, in order (`AttrSlot::Children`: the value folded as
an attribute's, else planned as a child), and plans the value of each runtime `innerHTML`,
`textContent` and `innerText` as a child too (`AttrSlot::Write::child`: its condition, whether it
renders nodes, whether it is a function). The DOM emitter skips `AttrSlot::Children`. A
textarea's `value` and `defaultValue` are planned as attributes like any other, the runtime one
with its value planned as a child expression too (`Write::child`, folded as a child's is), and
each emitter decides from the slots, after its own special case: the DOM moves a literal
default into the content (a string as the JSX text Babel makes of it, escaped then trimmed; a
folded string or number as a static expression's text), the server any default but `null`; the
element's children (and a `children` attribute the DOM would promote) are dropped, the roots in
them never lowered (the traversal's dropped roots). Refused in the DOM: a bare or boolean default
(a `{true}` child is a hole), which the DOM pipeline refuses before analysis from the plan's
syntactic precheck (`Prechecked::boolean_textarea`; `solid_emit_dom::precheck`).

**Removed 1.x attributes** (as built: `classList`, `on:`, `oncapture:`, `attr:`, `bool:`,
`use:` on native elements) are not refusals: an element records the first of its own
(`Element::removed`, left out of its attributes) and the DOM emitter reports the compile error
(`solid/removed-attribute`, Babel's message and the attribute's `line:column`) when it lowers the
template root holding it, over the root's native subtree in document order, so errors come in
emit order as legacy's do.

**Spreads on native elements** (as built) make every attribute but `ref` a prop of one value
(`Spread`: sources in a `SpreadForm`, props with their values as written, `$key` as its own
`SpreadEntry::Key`); the DOM emitter writes it as `spread(el, props, skipChildren)`, renames
stateful `prop:` keys and wraps a `style` prop when styles are not inlined, drops `$key`, and
applies the refs after it. What SSR reads beside that is mode-neutral too: whether a source reads
something reactive with the static marker ignored and whether it is a plain zero-argument call
(`Source::{dynamic, plain_call}`, which `SpreadForm` folds together with the marker), a prop
value's dynamic bit with tags counted (`SpreadValue::Expression::dynamic_with_tags`), the literal
it is as written (`literal`: `{true}`, `{1}`, `{"s"}`, unfolded) and whether it is JSX as written
(`jsx`), and whether a ref calls something outside its functions (`RefShape::calls`, Babel's
`callsOutsideFunctions`). JSX text keeps its span (`PlanNode::Text { value, span }`).

**Hydratable output** (as built) is the DOM emitter's alone; the plan only records three
facts SSR shares: an element's `$ServerOnly` attribute (`ElementFlags::server_only`), whether a
hole's value can render nodes when read (`Insert::renders_nodes`, Babel's
`canChildSlotAllocateIds`) and whether what it hands on is a function as written
(`Insert::bare_function`). From them and the options the emitter adopts roots
(`_$getNextElement(_tmpl$)`, no template for document shells and server-only roots), marks
holes with `<!$><!/>` pairs and `getNextMarker`, scopes holes (`_$scope`), finds `<html>`'s
children with `getNextMatch`, checks dev walks' tags, replays delegated events and writes
properties through `setProperty` (inventory §3.7).

Hydratable SSR (as built) reads the same plan and nothing more: every template lowered as a root
of its own (a root, a component's or a fragment's element) takes `_v$ = _$ssrHydrationKey()` as
its first temp, read right after its tag (so a statement root always has setup); each hole of an
element with several significant children (`ElementFlags::several_children`, Babel's count) is
boxed in `<!--$-->`/`<!--/-->`, a component child's too, never a nested element; and a child
hole whose value can render nodes (`Insert::renders_nodes`) and is dynamic or a function as
Babel's `isFunctionShaped` reads it (`Insert::function`, wrappers looked through) is
`_$scope(...)` around its escaped value. `$ServerOnly` is dropped as without hydration. The
hydratable-only forms of the constructs still refused (`ssrElement`'s flag and children thunk)
come with them. A hydratable `textContent` is `value || " "` whole: a condition inside it is not
lowered on its own (Babel lowers an `&&` there; on the server the memo buys nothing).

## Emitters

```rust
/// `solid_plan::order`: what an emitter tells the traversal about each root it lays out.
pub trait Lower {
    type Error: From<Unsupported>;
    /// Lays out `key` now (allocating its names), its setup going where `placement` says
    /// (in place, hoisted before its statement, or a class property arrow's body), and
    /// describes its output as a `Shape`: where the root's source expressions end up, inside
    /// which generated functions and statements. `inline` re-enters the traversal for one of
    /// the root's expressions while it is laid out (universal output lowers some nested roots
    /// in the middle of their parent).
    fn lower(&mut self, key: RootKey, placement: Placement, shape: bool,
             inline: &mut dyn Inline<Self>) -> Result<Shape, Self::Error>;
}
pub trait Inline<L: Lower + ?Sized> {
    fn walk(&mut self, lower: &mut L, expression: ExprRef, steps: &[Step]) -> Result<(), L::Error>;
}
pub struct Shape { pub setup: Vec<Stmt>, pub value: Out }
pub enum Out { Source(ExprRef, Vec<Step>), Clone(ExprRef, Vec<Step>), Function(Body), Seq(Vec<Out>) }

pub fn traverse<L: Lower>(program: &Program, plans: &Plans, lower: &mut L) -> Result<EmitOrder, L::Error>;
```

- `DomEmitter`: template HTML, walks, effects, delegated events.
- `SsrEmitter`: string arrays, escaping, hydration keys (as built so far: see **SSR output**).
- `DomEmitter::universal`: renderer calls (the `universal` module of `solid_emit_dom`).
- `DomEmitter::dynamic`: not a fourth emitter. The plan routes each `Element` to the DOM or the
  universal layout by its tag (see **Dynamic mode**).

Each emitter matches on the plan enums with no wildcard arm
(`#![deny(clippy::wildcard_enum_match_arm)]`), so a new variant does not compile until all
three handle it.

**SSR output** (`solid_emit_ssr`, `docs/legacy-ssr-inventory.md`; as built, step 5 slices 1,
2, 3a, 3b and 4). A native root becomes `_$ssr(_tmpl$N, ...values)`, its template the string parts legacy
writes (`ssr_template`): static attributes after SSR's planning (`$key` as `_key`, `xmlns` kept,
every stateful default renamed to its attribute, then the dedupe), `prop:` and event handlers
dropped with their values, text as written, folded values escaped (raw in an HTML
`<script>`/`<style>`; `ElementFlags::foreign_raw_text`, Babel's `isInForeignContent`, is a plan
flag from one walk made only when such an element is planned), closing tags always. Templates are
registered after the ASCII conversion and deduplicated on the converted parts.

Each child hole is a `_v$` temp (behind a thunk when it reads something reactive); a runtime
attribute is written in place when it reads nothing reactive (tags count:
`AttrSlot::Write::dynamic_with_tags`) and is a thunk in a temp otherwise: `_$ssrAttribute`, the
nullable `class`/`style` wrapper (its parameter a `_v$` taken first), a quoted template literal
(`Write::template`), `style` and `class` objects serialized property by property with Babel's
folds applied; a ref is a `_ref$` temp the template does not read. Runs of two or more adjacent
attribute thunks become `_$ssrGroup` temps, named from the last run; stateful properties' temps
come last and never group. The layout records the temps and values; the splicer declares them:
as one `var` before a statement root's statement (the declarators before it split off), or, for
a root in an expression, assigned in a sequence before its value and declared bare where Babel's
`Scope.push` puts them (the innermost block, a loop's body made a block, a switch's function, a
function's parameters outside it, an arrow called in place as parameters, an expression arrow's
body made a block, a class field arrow's body), each scope's names in lowering order
(`RootLayout::order`).

Escaping (Babel's `escapeExpression`) is a rewrite of each hole's value as it is built, not a layout
decision: it allocates no name and creates no function or statement, so nothing the traversal or the
names depend on changes; it decides only whether `_$escape` is imported, which the builder requests
as it wraps (imports print in a fixed rank order, so when a request comes does not matter). It
leaves a native element as it is (Babel's `wontEscape`: the element is a root of its own, lowered
later) and so a fragment of one native element; it records the elements it left, and a template of
one part is built there as its name alone, `_tmpl$N`, with no `_$ssr` call; its temps (a ref's, a
select value's) are assigned in a sequence before the name and declared bare in the scope around
it, as any root's in an expression (`var _ref$; … (_ref$ = r, _tmpl$2)`, simplification step 9;
legacy wrote the name before placing them, and dropped them with the roots in them). That
answer is still the builder's, not the layout's: the template is registered either way, so only the
`ssr` import depends on it, and the builder requests that import as it writes a call.

Coverage pragmas (`{/* istanbul ignore next */}`, `{/* c8 ignore next */}`) are placed as legacy
places them, by the same mechanism (`solid_plan::Coverage`, on syntax alone): each run of them
before an element's first other child is re-attached to the run's first comment, and the
`children` getter it guards (`Component::children_pragma`: the element's own, or that of the
nested component the run sits just before when legacy's estimate says it writes a getter) takes
that span, so codegen prints the run ahead of it. The JSX pass re-attaches the comments once the
layout succeeds; a run no getter takes (a native element's, a lowered `<Show>`'s) prints nowhere,
as in legacy.

Nested roots (slice 4) are lowered where legacy's deferred walk meets them in the output. The
emitter describes each root's output to the traversal (`shape.rs`, mirroring `build.rs` and
`build_component.rs` function by function: temps as setup, thunks, getters and memo arrows as
generated functions, escaping adding none), and the traversal tells the emitter where a root's
setup goes (`Lower::lower(key, placement, shape)`; `Placement::of_site` for the roots no other root
holds). The builder leaves the roots in the expressions it moves raw, and the splicer walks each
built output as legacy's deferred walk does: a root it meets in a statement list's `return` (a
source function's, or a generated getter's or thunk's) hoists its temps before that `return`, any
other lowers in place, its temps declared bare in the innermost function the output puts around it
(a hole's thunk, a getter, a memo's arrow, a callback made a block), which is where Babel's
`Scope.push` puts them. A generated declaration's JSX (a static `{<b/>}` child's temp) lowers in
place in SSR (`traverse` refuses it for the DOM). A memoized condition in a child hole hoists its
outermost test: `(() => { var _c$ = memo(() => test); return () => value; })()`, the `_c$` named
before the hole's `_v$`.

A lowered `<Show>`'s ternary is built from the moved `when` and `fallback`; its consequent is the
`<Show>` element itself, moved into the ternary with its children untouched (the sources of a
root skip a lowered `<Show>`'s children), which the splicer builds as the root `ShowBody` where
the output puts it: so its temps go to the scope around it, and the escaper treats it as the
fragment it stands for. A callback child's body is the consequent with each `u()` replaced by a
copy of `when` (keeping the call's node), the root `ShowCallbackBody`, found by its body's node
(`Root::jsx`).

`this` captures take the DOM's placements (`EmitOrder::captures`) with SSR's two twists: a
function's bare temps go above its capture, except in a class property arrow, whose body is
`{ const _self$ = this; var …; return value; }`; and the capture arrow around a statement root
with no function parent, the first function body legacy's walk enters, takes the root's temps:
`const a = (() => { var _v$ = …; const _self$ = this; return _$ssr(…); })();`. The roots left
raw in those temps are then lowered there, in place, while the statement is walked: the traversal
moves that root's setup into its value's function (SSR only), and the splicer declares their
temps at the arrow's top.

A component is `Comp(props)`, or `_$createComponent(Comp, props, "Tag"[, "loc"])` under
`sourceNames.components`; its props object is the one the DOM writes (getters, inline
conditions, inlined calls, spreads and `mergeProps`, refs), and a ref that calls something wraps
the call in an arrow called in place, `(() => { var _ref$ = f(); return Comp(…); })()`. The
children follow Babel's SSR `transformComponentChildren`: a static child as it is, a dynamic one
behind a thunk, and behind `memo` too when Babel counts several children
(`Component::several_children`, its `filterChildren` count, where whitespace text that does not
start with a line break counts though it renders nothing); one element, component or fragment is
a getter's body (a ref's setup split out of its arrow), several children an array; the getter
takes a thunk's or memo's body. A fragment is `[]`, its child, or an array spanned like the
fragment, its dynamic children behind `memo`. Elements inside components and fragments are
templates lowered in place: their temps are assigned in a sequence and declared bare in the scope
around the root (`RootLayout::bare`, in the order legacy finishes the templates), even when the
assignment ends up in a generated getter: legacy pushes them to the scope that is current when it
lowers the component. A component child of a native element is lowered whole before the hole
takes its `_v$`, and escaped unless the element's text is raw. A component `ref` written without
an expression (`ref`, `ref="x"`) is a prop as written in the plan (`PropEntry::is_literal_ref`):
SSR passes it, the DOM's ref protocol drops it.

A textarea's default value (its `defaultValue`, else its `value`, not `null`) replaces its
children (Babel's `transformSpecialCaseAttributes` replacement, which the SSR special case
returns): a string as the JSX text Babel makes of it (escaped, then trimmed as JSX text), a value
known at compile time as static text (escaped unless raw), any other a hole that never takes
`_$scope`. Its children are dropped with the roots in them; a bare or boolean value is empty
content, and a boolean child property writes no content.
Legacy reads the replacement for the content and the markers (one child, never boxed) and the
authored children for `has_children`, which the replacement makes true anyway; nothing else reads
either, so no plan flag is involved.

Child properties (`innerHTML`, `textContent`, `innerText`, `children`) follow Babel's SSR
`transformAttributes` on the planned attributes (deduplicated, so each is its last occurrence):
any `innerHTML` with a value leaves the element's children unescaped, and without JSX children
(a whitespace text counts, a `children` attribute the DOM promotes does not) the last one with a
value is the content, after the JSX children's place: a `children` on a void element is dropped,
a bare one is nothing. A value known at compile time is written into the markup (escaped unless
the text is raw; `innerHTML`'s opaque to `validate`; a number as written), any other is a hole
whose `_v$` comes last: a thunk when it reads something reactive, its tests memoized for a
condition, escaped unless raw, in `_$scope(...)` only for `children`, and a `textContent` one
groupable with the attribute thunks beside it (a group member that is not a thunk is inlined as
it is, Babel's `unwrapExpressionArrow`). Hydratable output writes a `textContent` as
`value || " "` (`ChildValue::TextNode`, folded for a literal), importing the memo when it is
dynamic under `wrapConditionals` (Babel's `transformCondition` meets the `||`). Refused: a
boolean value, and a hydratable `textContent` whose value is a condition (the `||` would be
transformed as one).

Selects and options read `Element::selection`, a mode-neutral fact of the attributes as written
(`Selection::Select`: the first `value` attribute; `Selection::Option`: the last `value` and
`selected` with a value, else the option's text, entities decoded and whitespace collapsed, its
one runtime child, or `Unknown` for markup), each value with what it folds to as an attribute's
and as a child's. A bound `<select value>` declares `_s$ = _$ssrSelect(value)` after its
template's key (a string as written, a folded value as its literal) and its `value` attribute is
not planned; every hole of its template below it (a child expression, a component, a spread
element, a child property, a textarea's value; not a spread element's own children, not another
template) renders under that state: `_$ssrIn(_s$, () => value)` after the escape and before the
scope, a thunk staying one (`() => _$ssrIn(_s$, () => body)`). An `<option>` outside an unbound
select gets `_$ssrOption(value[, select | undefined][, own])` after its attributes, an
attribute form written in place, or a groupable thunk when it copies a source expression (its
`value` or `selected` expression, or its one child, which its attribute or child keeps:
`Sources::reserve` copies them before the template takes anything; a copy holding JSX is the
traversal's "JSX in a copied expression"). Refused: a folded object as a select's value, a
function value written as it is in a bound select's hole (`_$ssrIn` would unwrap its body).

A link-claim anchor (Babel's `isLinkClaimCandidate` on the planned attributes) gets one hole
after its attributes: `_$ssrLinkClaim(_lk$N)` when its link attributes (`href`, `target`, `rel`,
`download`, `link`, `aria-current`) are static, their object registered once per set of entries
and declared after the templates; otherwise each dynamic one is assigned, as its hole evaluates
it, to a `_lv$` declared bare where the root's in-place temps are (pushed as it is allocated, so
before its template's temps), and the hole is `_$ssrLinkClaim({ href: _lv$, … })`, behind a
groupable thunk when one of them reads something reactive. A link attribute's template literal is
escaped whole, as the value it assigns.

A native element with a spread is one call, Babel's SSR `createElement`:
`_$ssrElement("tag", props, children, hydrating[, skip, markup])` (`spread.rs` lays it out,
`build_spread.rs` builds it). The props are its sources in order, one as it is and several as an
array: a spread as written, behind a thunk when it reads something reactive (the marker ignored),
or the callee of a plain zero-argument call; the attributes written since the previous spread as
an object spanned like the spread after them (the element's after the last), a value with tags
counted a getter; `ref`, `prop:`, handlers and a `children` prop beside JSX children dropped,
`$key` as `_key`. The attributes after the last spread that are markup (not a child property,
`$ServerOnly`, a textarea's value, an anchor's link attribute or JSX) are baked into the markup
argument as the template path writes them, from the literal as written (each attribute's markup
ASCII-converted as inside a tag), any other expression `_$ssrElementAttribute("key", value)`; their
keys are skipped on every source by a `_sk$N` predicate declared once per set of keys after the
link objects. A ref that calls something is evaluated in the markup thunk, after it:
`() => (ref, "markup")`, `() => markup + (ref, "")`, or `undefined, () => (ref, "")` without a
tail. The children are text decoded and escaped, a static expression as a template of one part
(`_$ssr(_tmpl$N)`, registered as written under a raw-text element), a hole's value or a
component's call escaped and, in hydratable output with several children, between marker
strings; a native child lowered in place but not as a template of its own (Babel's `topLevel`:
no hydration key, no attribute groups) and a spread child as its own call; one child alone,
several as an array, none `undefined`, behind a thunk in hydratable output or under a `select`.
`hydrating` is `true` for a hydratable element lowered as a template of its own (a root, a
component's or a fragment's element), and a spread element in a template is a hole of its own,
neither escaped nor boxed. Its source objects are props sites for `hoistProps`, like a
component's. Escaping leaves it as it is (a native element), and it has no temps.

The props object's leaf builders (keys, `name: value`, getters, the component ref method and its
callable test) are one copy in `solid_props`, a crate below both emitters; each is `#[inline]`,
so the DOM's hot path keeps them inlined without LTO (measured: no change, `simplification.md`
step 27). Each emitter's `build_component.rs` keeps what differs: the walk over the layout, the
callee (SSR keeps a tag's reference id), memo wrapping, and SSR's temps and hoisting. Universal
output, the third user, writes the DOM's text exactly, so it lives in `solid_emit_dom` and calls
them there (see **Universal output**).

`hoistProps` (on by default; `hoist.rs`) turns each component props object with a getter, inside
a function in the output, into a module-level constructor whose getters are shared and read what
they close over off the instance (`new _P$(captures…, data…)`, `_m$` slots, `_d$` descriptors). It
is the last step of the SSR `jsx` pass: one post-order walk over the spliced program, as legacy's
pass is, so inner sites are decided and rewritten first and an outer body reads them as the `new`
they become; names come from counters of their own (`_m$`, `_P$`, `_d$`, Babel's `_p` sequence),
checked against the source's names only, in that walk's order. The walk runs only when a component
wrote a getter. It does not analyze the output: what a getter closes over, and in which order, is
what its output reads (a nested template's temps come before the values written in place, a folded
value reads nothing), but every question about a binding is answered from facts. A source
identifier keeps its reference into the untouched tree's `Scoping` (moved, or copied by the
builder onto the identifiers it writes for a source binding: a component's tag, an assignable
ref's target and its `!!a` test, every clone made with its semantic ids); whether it is
module-level, mutated (a source write the output keeps, or a generated one: an assignable ref's
`el = r$`; the writes in the source the builder drops, handlers and `prop:` values, are counted out
lazily) or redeclared comes from `Scoping`, whether it is declared before the site from the
declarations the walk has entered (a function declaration not entered yet hoists by its flags). The
output's own names are described by the `hoist::Registry` the builder and the splicer fill while
splicing: each bare temp with its root and where its `var` lands (the program's scope, a function's,
an arrow's parameters), each component with its root and the `_ref$` its setup calls, each `this`
capture with the source node it is placed in, and the span starts of the capture arrows around
module-level roots, which legacy treats as module-level code (not a class property's). A bare temp
of the site's own root moves into the getter (its `var` removed from the program as it stands
after the walk, so one inside a body hoisted since stays, as legacy's cleanup never sees it); one
declared as a parameter blocks the site; another root's temps are declared inside the body. A
receiver use (`this`, `super`, `new.target`, `arguments`) outside a function of the body's own
and a private name block it, as legacy's scan does. `solid-diff --facts` checks every object
legacy's planner considers (recorded behind its `trace` feature): the verdict, the captures in
order and each method's moved temps.

Errors come as legacy raises them, in lowering order: a removed attribute when its element is
reached, a fragment child when it is met, `validate` when the root is finished (on the markup's
tag skeleton, under `<svg>`/`<math>` for a namespaced root, not for an `<html>` shell with a
content hole). The splicer repeats the SSR walk's own rewrites: every class property arrow's
expression body becomes a block.

A statement root's temps are one `var` before its statement, whatever function bodies the
statement holds. (Legacy's walk lets the first function body it enters before the statement is
done take them, declaring them where the root cannot read them: issue 08. The rebuild refused
those modules until `simplification.md` step 16.) A root wrapped in its own `this` capture arrow
at module level keeps its temps inside that arrow, where the capture is declared.
One dynamic component child wrapped without a memo helper is a thunk, which the getter takes the
body of, so the getter returns it as written (legacy's getter took the body of any call with a
function first argument: `simplification.md` step 15). Only a component's ref setup, a call the
transform builds, is split out of its arrow into a getter; a written zero-argument arrow call is
returned as it is. A hydratable
`textContent` known to be `null` or `undefined` (`Write::nullish`) is the space Babel evaluates
`value || " "` to. A lowered `<Show>` that is a root of its own is its wrapper fragment to the
escaper (escaped), only one that is not stands for its consequent. A group member's arrow is
unwrapped in the shape too (`Step::Unwrapped`), so the traversal meets its root as an
expression, as legacy's walk does.

**Order.** Every generated name (`_el$N`, `_tmpl$N`, `_c$N`, `_ref$N`, `_o$N`), the built-in
import order and the delegated-event order follow the order legacy lowers roots in. Legacy gets
that order from two walks over the tree it is rewriting: the transform walk processes each
statement list (a `var` initializer or `return` root hoists its setup before the statement;
other roots lower in place, their replacement not walked), and after each statement, then over
the whole list at its end, a deferred walk lowers the raw JSX it meets, walks each replacement
at once and processes every function the transform walk has not. So a nested root lowers where
its parent's output puts it and when: with the statement, or at the end of the list when the
parent's setup is hoisted; a root a generated getter or thunk returns hoists its setup into that
function. `solid_plan::traverse` replays both walks read-only on the untouched tree: at each
root it asks the emitter to lay the root out and to describe its output (`Shape`), and walks
that shape as legacy walks the replacement. The emitter lays out every root in that order with
one shared `Names` and `Imports`; only then does the `jsx` pass splice, a nested root built when
the expression holding it is moved into its parent's output. Errors are reported in that order
too. The shape is written next to the builder that writes the code (`emit_dom/shape.rs` and
`build.rs`), and the two must agree; `solid-diff` and its nested-root probes check that they do.
A root the walks never reach is one legacy never lowers when its parent's shape leaves out every
source expression holding it (SSR's handlers and `prop:` values, with the JSX in them, and an
extra element of a `[handler, data]` array: a part of an expression the shape writes, an element
of it, holds only what that part holds, resolved on the parent's source JSX by the end check);
one an expression in the shape still holds (a root the walks miss) is refused as "JSX dropped from
the output".

Neither walk, nor the splicers, finds a node by its span (as built, TSRX slice S1): a generated
node may carry an empty one. The JSX classification pass records where each subtree that holds
JSX ends (`solid_semantic::Extents`: semantic analysis numbers nodes in pre-order, so a subtree
is the range of ids from its node to its last one; JSX's own structure is left out), and the
plan says which roots each root holds (`Root::parent`). The traversal skips a statement or an
expression whose range holds no root still to lower (pending roots are keyed by `Root::jsx`, the
JSX node a root is), and a root that holds none (a count per root); the DOM splicer lowers the
roots in an expression it moves when the expression's range holds one; SSR finds a `<Show>`
callback's body by its node. The source-text prefilters (a root's `this`, a function body's
brace) read an empty span as holding anything. `solid_compile::transform_module` compiles a
module another frontend built, and a test compiles one with every span cleared to the same code.

`traverse` takes the output mode (`solid_plan::Mode`), because the SSR transform walks
differently in two places. A root's setup in an expression is not an arrow called in place but
the assignments of a sequence before its value (`(_v$ = init, _$ssr(_tmpl$, _v$))`), its names
declared bare elsewhere; and a class property arrow's expression body is lowered at the field,
whatever it is (its parameters never), while a block body waits for the deferred walk after the
class (`Plans::block_class_arrows`, against the DOM's `deferred_class_arrows`). A JSX root in a
generated `var` lowers in place in SSR and is refused in the DOM (no DOM shape has one).

`Mode::Universal` walks as the DOM does except at a class property: legacy's universal transform
walks any value there as an ordinary expression (an arrow's root body lowers in place, an arrow's
parameters and block body with it), so nothing is lowered out of order and the splicer lowers a
class property's root as any expression. In a declaration with a bare JSX initializer, a root
under TypeScript wrappers is left by the transform walk for the statement's deferred walk (or the
list's, when it is split off before a bare root's setup), as legacy's universal transform leaves
it; such a declaration (`Plans::wrapped_beside_bare`) keeps universal output off the traversal's
fast path. Legacy's universal transform also lowers some nested roots
in the middle of their parent (static attribute values, refs, holes, spread children): the
traversal can be re-entered from `Lower::lower` through `Inline`, which runs the transform walk
over one of the root's expressions with the traversal's live state. `State` does not own the
emitter for that reason: every walk takes it as a parameter, so the emitter can hand itself back.
The DOM and SSR ignore the hook.

**Found by fuzzing** (`solid_fuzz`, refused or matched): a module declaration outside the program's
or a TypeScript module block's body (not JavaScript, parsed anyway); a root whose value is another
root as written (a fragment's or a `<Show>` body's one child, which legacy lowers in a later pass:
every root in SSR, a synthesized root in the DOM); a DOM marker claimed for a node that does not
declare it (legacy hands the name to whatever it walks next, in another root if need be: a claim
taken by another node, left untaken, or any insert marker the finished root does not declare); an
`<option>` with two `value` or `selected` attributes; in SSR, a module-level declaration where one
declarator's root is wrapped in the `this` capture and another's has setup. Matched: the `this`
capture's arrow around a root is a function legacy's deferred walk enters (the traversal walks the
root's value inside it, a lowered `<Show>`'s body and fallback in the order that walk meets them);
generated arrows (the dummy node) are never source callees in the SSR splicer; a `children`
expression that stays an attribute (beside JSX children, or on a void element) counts for
`detectExpressions`; the taken names leave out what lowering `<Show>` removes (a lowered callback's
parameter and its `u()` reads); a lowered `<Show>`'s `when` identifiers get static values. In
universal output: a condition's test holding an element is decided as lowered (the element is a
call, so reactive; a fragment there as reactive as the value it lowers to), and a root lowered inline, met again by the
transform walk of a generated function around it, has its output walked by that walk too (legacy's
walk goes through the lowered code and processes the getters in it), before what follows. Legacy's
`detectExpressions` reads a `children` expression attribute promoted to the element's child as an
attribute too (a folded one still names a walk). In SSR: a module-level declarator's root after
another's `this` capture arrow loses its temps to that arrow (refused), the capture arrow that takes
a module-level statement root's setup is walked by the deferred walk alone (each root met there
lowered and its output walked at once, never processed as a statement list), an arrow called in
place keeps its temps as parameters when its body becomes a block for a capture, and `hoistProps`
reads the `undefined` a spread element's call writes as a binding of that name (refused when one
exists). The refresh pass matches legacy's two quirks: a generated statement (spanned at 0) counts
as a render call when one starts the module, and every label a jump names is taken.

## Universal output

`generate: "universal"` (`docs/legacy-universal-inventory.md`) is `solid_emit_dom`'s `universal`
module behind `DomEmitter::universal`. Components, fragments, holes and conditions are laid out
and built by the DOM's code under the options universal shares (`UniversalOptions::shared`: its
module and wrappers, every DOM-only option off), with universal's helper ranks
(`createTextNode`, `memo`, `effect`, `createComponent`, `mergeProps`, `spread`, `insert`,
`insertNode`, `setProp`, `ref`, `applyRef`, `createElement`, then built-ins) and two of its
quirks: a component ref the protocol drops (`ComponentRef::Dropped`, or written without an
expression) still names a `_ref$` and imports `applyRef`, and a class property's root lowers as
any expression. A native element is a `NativeLayout`: the root's subtree flattened as legacy merges
each element's results into its parent's, the declarations (`var _el$ =
_$createElement("tag", { props })`, text nodes) first, then the calls (`insertNode` for each text
run and nested element, each element's refs with the last written first, its `setProp`s and
`spread`, then each hole's and component's `insert` with its anchor), then the root's one effect
for every dynamic attribute of the subtree (`_$effect(() => v, (_v$, _$p) => …)`, or a block
getter of `{ e: v1, t: v2 }` and a guarded write per slot), the bare `createElement` call when
nothing else is needed. Attributes are props as written; a dynamic one (it reads something
reactive, no static marker before it, an effect helper configured) is an effect slot, a static one
an init prop folded as Babel folds it in place. A ref follows the DOM's protocol. A spread element
passes its sources and running objects to `_$spread(el, props, hasChildren)` (one as it is,
several as an array): a source behind a thunk when it reads something reactive (the marker
ignored), the attributes after the first spread and every dynamic one in running objects (a
getter, its condition's tests memoized inline), a static attribute before the first spread and
any `prop:` attribute set on its own with `setProp` (or the effect).

The plan carries what universal reads under `PlanOptions::universal`: every attribute as written
(the removed 1.x forms and `_hk` are attributes like any other; `Element::removed` is still
recorded), a handler's dynamism and whether it is a called function (`AttrSlot::Event::dynamic`,
`Handler::called_function`, which the DOM never reads), a string attribute's literal span
(`AttrSlot::Inline::text_span`, `SpreadEntry::{Prop, Key}::text_span`), a spread prop's in-place
fold and inline condition (`SpreadValue::Expression::{fold, condition}`, with its container's
span), and a child hole's condition decided
on its branches as legacy has them when it decides: already lowered, an element or component a
call, a fragment its value (`[]`, its one child's value, or an array of them, whose elements
legacy reads with no static marker; a dynamic child is a `memo` call, a thunk without a memo
helper, `PlanOptions::memo_wrapper`; a child holding JSX,
left raw for the deferred walk, is its source with tags when static, the `memo` call when dynamic).
A fragment deeper in a branch, under a condition, a logical expression, an array or a sequence,
is its value read with no marker (its one child's marker included), beside the branch's tagless
reads and any element in it; under anything else it is refused (batch 5). Without a memo helper,
a dynamic fragment child holding JSX is a thunk, and a zero-argument call's callee is read as it
is. A `children` attribute is never a universal prop: without a spread the last one, and with
one the last static one before the first spread, is the element's only child when it has no JSX
children (no `textContent` reset, no void-element rule, strings decoded), and a spread's
`hasChildren` reads the JSX children only.

A universal root's output is described to the traversal like a template's (`universal::shape`,
next to `universal::build`): its declarations' props, then its calls (refs as the DOM's, `setProp`
values, spread sources and running objects with their getters, holes as the DOM's, components and
fragments in place), then its effect's getter. The roots nested in deferred positions (dynamic
attributes, spread sources and props after the first spread, component props and children,
fragment expressions) are then lowered by the deferred walk as in the DOM. The ones legacy lowers
while it lowers their element (a static attribute's value, a ref, a hole, a spread child) are
lowered through the `Inline` hook at that point of the layout: `Lowering` reaches the module's
state through the `RootLowering` it lays out for (`Lowering::cx`), so it can hand that back to the
traversal, which lowers the roots in the expression (and processes the functions in it) with its
live state; the shape still lists the expression, and the deferred walk finds it done. A root
lowered inline leaves the `this` capture to its parent (legacy's `finalize_root_capture` runs for
the outer root only). A dynamic hole whose value is a root with setup is handed on as the arrow
that root lowered to (`Shape::LoweredCallee`, Babel's zero-argument call unwrapping of the
lowered value, spanned like the element). A lowered `<Show>` in a native element's hole is
visited the same way before it is wrapped: `when`, then its consequent, a root no source node
holds, lowered in place through `Inline::root`, then `fallback`; its condition is decided on the
branches as lowered (the plan's `show_condition` under `Branches::Lowered`: the consequent
fragment by its lowered value, the fallback as any lowered branch). A nested root's own `this` tag
(`Plans::this_tags`, universal only) is captured when the traversal lowers the root during an
inline walk, as legacy's component callee captures a tag that is not the current root's, and kept
otherwise (`EmitOrder::captured_tags`; `Callee::This` carries its node so the builder writes the
capture's name, spanned like the `this`). Found on the way, in the DOM too: a capture at the top
of a function in a statement root's built value was inserted twice, since the splicer walks that
value again; a capture is now consumed when it is placed.

## Dynamic mode

`generate: "dynamic"` with a renderer named `"dom"` (as built; without one it is universal
output, as in legacy) lays out each native element with the DOM renderer when its tag, as
written, is one of the renderer's, and with the universal one otherwise, in one traversal under
the universal transform's walk (`Mode::Universal`) and one lowering state. The plan routes: it
plans each element as its renderer reads it (`Element::universal`, from
`PlanOptions::dom_elements`), so the per-mode attribute rules and a hole's condition follow the
element, not the module. A universal element that a component or fragment holds under a DOM
element is left raw by legacy's DOM transform and lowered later by its universal one: the plan
makes it `PlanNode::Foreign`, a root of its own nested in its parent (`Plans::foreign`), which
the traversal lowers where its parent's output holds it (`Out::Root`) and the builder builds
there from the parent's expressions, as a `<Show>` body is. `Lowering::universal` says which
transform's components and fragments are being laid out (a template root starts a DOM
context): the dropped-ref quirk and the fragment array span follow it, and so do imports
(`DomEmitter::helper_import`: the universal renderer's own helpers first, as `_$name2` where the
DOM has a helper of that name (`insert`, `spread`, `ref`) and as `_$name` otherwise, then the
DOM's order with the wrappers and built-ins from the top module; legacy suffixed all of them,
until `simplification.md` step 18). A native child of the other
renderer directly in an element is legacy's compile error, raised by the emitter with each
transform's indentation. Hydratable output (dev or not) is the DOM emitter's, matched by the
`jsx/dynamic-hydratable` tasks; dev output without hydration is refused, since legacy's dynamic DOM
transform writes no stateful-property checks there (a compatibility flag the DOM emitter does not
grow).

The first compile error in lowering order stops the walk, in every mode. (Legacy records some
errors and goes on, reporting the last one: in its universal transform after a root lowered
inline, in its DOM and universal transforms after a root in a declaration, in its DOM
transform after a class property's root. The rebuild stopped replaying that in
`simplification.md` step 5.)

## Passes

```rust
pub trait Pass {
    fn name(&self) -> &'static str;
    fn needs(&self) -> Needs;
    fn run<'a>(&self, module: &mut Module<'a>, cx: &mut PassCx<'a, '_>);
}

pub struct PassCx<'a, 'f> {
    pub ast: AstBuilder<'a>,
    pub facts: &'f Facts,
    pub plans: Option<&'f Plans>,
    pub names: Names,
    pub imports: Imports,
    pub diagnostics: &'f mut Diagnostics,
    pub server_functions: Vec<ServerFunction>,
}
```

The order is fixed in `solid_compile`: `lazy`, `refresh`, `server_fns`, `jsx`, `dce`. Each pass is
on or off through options. The `jsx` pass emits in `EmitOrder` and splices afterwards (see
Emitters); every decision was made in the plan, before anything changed.

`dce` starts from read counts the dead-code fact computed on the untouched tree and decrements
them as it removes code, in rounds on the tree; it never re-analyzes or prints in between.

## Hosts

`solid_node` decodes napi options into `CompileOptions` and calls `compile`. The existing exports
stay, each as a pipeline with one pass:

| Export                | Passes                                               |
| --------------------- | ---------------------------------------------------- |
| `transformLazy`       | `lazy`                                               |
| `transformRefresh`    | `refresh`                                            |
| `transformDirectives` | `server_fns`, `dce`                                  |
| `transform`           | `jsx`, plus any requested in the new `passes` option |

The napi option and result types belong to the host (`src/options.rs`): `src/rebuilt.rs` decodes
them for `solid_compile`, and `src/legacy.rs` for legacy, which takes plain Rust options and does
not depend on napi. Of legacy's Rust API the host re-exports only what the README documents
(`compile`, `compile_program`, `CompileOptions` and its field types, `CompileOutput`,
`CompileError`, `style`, and without `node` `project_tsrx_for_typecheck`). At the cutover those
come from the rebuild or go, and `src/legacy.rs` goes with legacy.

`projectTsrxForTypecheck` is not a pipeline: the host (`src/typecheck.rs`) runs legacy's TSRX
frontend and projection, then `solid_tsrx_typecheck`, and converts the offsets to UTF-16.

Every export defaults to the rebuild (the cutover, `docs/cutover.md`). For `transform`,
`SOLID_COMPILER_PIPELINE` unset or `new` compiles every `dom`, `ssr` (hydratable or not),
`universal` or `dynamic` (not dev without hydration) module the rebuild implements on the
rebuild and the rest (refusals) on legacy (a broken invariant is the internal compile error
`solid/internal`, never a fallback); `legacy` compiles every module on legacy (the
rollback switch); `both` does what `new` does and fails when a module the rebuild compiles
differs from legacy in code, map, `css` or `cssHash`. With `SOLID_COMPILER_STATS` also
set, the host counts per generate mode how many `transform` calls the rebuild compiled and how
many fell back, with the refusal reasons, and reports them when the process exits: to stderr
for `1`, otherwise as one JSON line appended to the file the variable names.

The Vite plugin can then call `transform(code, { passes: { lazy, refresh }, ... })` once instead
of three times (a change in `solidjs/solid-vite-plugin`, after this lands).

`solid_dev` is a command line for working on the compiler:
`solid-dev App.tsx --mode ssr --dump facts|plan|output`.

## Adding a feature

- **A new JSX slot** (say `prop:` comes back): add `Slot::Prop` handling in `plan::build`, then
  follow the compile errors through the three emitters. Add a fixture per mode.
- **A new built-in** (like `Repeat`): add it to `BuiltIn` and to `SolidImports`; the plan routes
  it as `Callee::BuiltIn`; each emitter matches it.
- **A new pass** (say `"use client"` islands): implement `Pass`, declare its `Needs`, add it to
  the order in `solid_compile`, add an option. Every host gets it.
- **A new warning**: push a `Diagnostic` with a new code; document the code in `DIAGNOSTICS.md`.

## Tests

- **Rust fixtures** per crate: `crates/<crate>/tests/fixtures/<case>/input.tsx` and one
  `output.<mode>.js` per mode, run by a shared harness without Node.
- **Corpus ledger**: the contract above.
- **Snapshot harness** (`crates/solid_diff`): runs the rebuilt exports over every input
  (fixtures, this repository's Solid 2 code, the fetched corpus) and 84 tasks (each mode, one
  variant per option, each pass, the Vite chain) and compares a hash of each field (code, maps,
  CSS, metadata, error message) with a snapshot: `crates/solid_diff/snapshot.tsv` (committed,
  the in-repo inputs) and `corpus/.cache/snapshot.tsv` (the corpus, recorded locally or as a CI
  artifact). `cargo run -p solid_diff --release`; `-- --record` accepts an intended change.
  While legacy is in the tree, `-- --legacy` compares the two compilers in-process, byte for
  byte (`docs/legacy-removal.md`).
- **Benchmarks**: `benches/compile.rs`, under CodSpeed in CI.
- **Structure**: `tests/structure.rs` for crate dependencies and the `analyze` rule.

## Migration

New crates are built beside `crates/solid_legacy` (today's code, moved unchanged). Each step ends with the corpus at zero moves.

1. **Gates** (done, local): corpus, ledger, benchmarks.
2. **Base**: `solid_kernel`, `solid_syntax` (TSX only), `solid_semantic` with `scoping`, `imports`,
   `jsx`. Checked by comparing classification with `shared/classify.rs` on the corpus.
3. **Small passes**: `lazy`, `refresh`, `server_fns`, `dce` on the new pipeline. The old napi
   exports switch to it one at a time.
4. **JSX DOM**: `solid_plan` and `DomEmitter`. `transform` with `generate: "dom"` switches.
5. **SSR, universal, dynamic.**
6. **TSRX** lowered directly (`docs/legacy-tsrx-inventory.md` §8; S1, the span-independent
   traversal, is built, and S2: the frontend shared with legacy, `solid_tsrx`, reports its
   errors as legacy does). Legacy's CSS engine has moved once into the shared leaf crate
   `solid_style`, and the typecheck projection's back end into `solid_tsrx_typecheck`; legacy
   imports both. Decided: TSRX without source maps stays refused until
   the cutover, where its comment placement changes as an intended ledger change. Then
   `crates/solid_legacy` is deleted. S3 is built: with source maps the rebuilt `transform`
   compiles TSRX control flow through the lowering moved into `solid_tsrx` (see Syntax), and
   S4 its template sites (dynamic tags, shorthand attributes, raw scripts), and S6 its scoped
   styles: legacy's whole lowering, `style_projection` included, is `solid_tsrx::lower::frontend`,
   which legacy and the rebuild both call. It refuses TSRX without source maps (legacy clears
   every span then), a built-in tag at offset 0
   when the module binds that name (legacy keys shadowing by span start, so one shadowed
   generated tag shadows them all). SSR `hoistProps` finds each props object's site by the
   object itself, since generated components share offset 0; it refuses only an object legacy
   would consider (spanned where a component starts) that is not a props object the output
   wrote, at a start two different components share.
7. **Simplification.** Byte-identical replacement carries legacy's quirks over on purpose; each
   one lives in a named place so it can be removed afterwards. One quirk per change: choose the
   simpler behavior, accept its output change in its own ledger commit, delete the code that
   reproduced it. Candidates:
   - static values that depend on statement position and mode (`solid_semantic` bindings);
   - numbering in legacy's deferred-lowering order (`solid_plan::traverse`), and with it the
     emitter's `shape.rs`, which must mirror `build.rs` function by function;
   - the Babel-compatible printer used only for refresh signatures;
   - template order, the `xmlns` spread prop, unused SSR `var`s.
8. **Proof.** Implement one real feature on the new architecture and record everything it had to
   touch, against what the same feature touches in legacy. This is the check that the rebuild
   made features cheaper, not just better structured.

Until step 7, output changes are separate ledger commits after the step that makes them easy,
never inside a step.

## Open questions

- **Plan cost.** The plan is one more allocation per JSX root. It should be cheaper than today's
  repeated parses, but step 4 must show it on CodSpeed before the DOM path switches.
- **`oxc_traverse`.** It keeps `Scoping` correct while passes add bindings, at some cost per node.
  The alternative is `VisitMut` plus `Names`, which needs no scope updates if only the generated
  names are new. Measure both in step 3.
- **TSRX lowering.** The `FlatTape` → oxc 0.144 lowering is unproven. Step 6 starts with a spike.
- **Client/SSR sharing.** Parse, facts and plans do not depend on the output mode, so a host cache
  could serve both compiles of a file. Deferred until the pipeline exists and we can measure it.
