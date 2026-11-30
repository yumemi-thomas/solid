---
"@solidjs/compiler": patch
---

`transform` takes an experimental, opt-in `passes` option: `transform(code, { ...options, passes: { lazy: true, refresh: { bundler: "vite", fixRender: true } } })` runs the `transformLazy` and `transformRefresh` passes (with this call's `filename` and `sourceMap`) before the JSX transform, in that order, with one parse and one print instead of three calls. The result has one map against the source. `refresh` takes `true` for `transformRefresh`'s defaults or its `bundler`, `fixRender`, `granular` and `importSource` options. Without `passes`, `transform` behaves exactly as before.
