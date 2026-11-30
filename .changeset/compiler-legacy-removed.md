---
"@solidjs/compiler": patch
---

The previous compiler implementation is removed: every module compiles on the rebuilt compiler, and nothing falls back. `SOLID_COMPILER_PIPELINE` (and `SOLID_COMPILER_STATS`) are no longer read; to go back to the previous implementation, pin the previous release. The Rust API (`compile`, `compile_program`, `CompileOptions`, `CompileOutput`, `CompileError`, `style`, `project_tsrx_for_typecheck`) keeps its names and signatures, now on the rebuilt compiler.

`transform` rejects some code with a compile error instead of compiling it to something wrong:

- `solid/module-declaration-position`: an `import` or `export` declaration outside the top level of a module.
- `solid/ref-optional-target`: a component `ref` that is an optional chain other than `object?.property` (`ref={a?.[k]}`, `ref={a.b?.c}`, `ref={a?.()}`), which nothing can be assigned to. Babel drops such a prop silently.
- `solid/option-value-jsx`: in SSR output, JSX in an `<option>`'s `value`, `selected` or sole text child where the server reads it again to mark the selected option, which rendered the JSX twice.
- `solid/internal`: an internal compiler error, reported instead of output when an invariant breaks.
