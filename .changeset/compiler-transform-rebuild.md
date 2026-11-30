---
"@solidjs/compiler": patch
---

`transform` now runs the rebuilt compiler by default, as the other exports already do. It writes byte-identical output, and the modules it does not handle yet still compile on the previous implementation. To route every module back to the previous implementation, set `SOLID_COMPILER_PIPELINE=legacy` in the environment of the process that loads the binding (the Vite dev server or build, a test runner, a bundler worker) and restart it.
