# Corpus gate

Real-world Solid code that every compiler change runs against. It catches what the hand-written
fixtures miss, and it is the contract for rebuilding the compiler: the rebuilt compiler must
produce the outputs recorded here.

## Pieces

| Path                          | What it holds                                                             |
| ----------------------------- | ------------------------------------------------------------------------- |
| `sources.json`                | Repositories under permissive licenses, each pinned to a commit           |
| `.cache/`                     | The fetched sources (ignored by git; third-party code is never committed) |
| `ledger/<source>.json`        | One line per file: a hash of each task's output, and the Babel verdicts   |
| `lib.js`                      | The tasks, hashing and comparison                                         |
| `../scripts/corpus.mjs`       | The command line                                                          |
| `../__tests__/corpus.test.js` | The native half of the gate inside `vitest`                               |
| `../benches/compile.rs`       | The performance gate, which also reads a sample of the corpus             |

## Commands

```sh
node scripts/corpus.mjs fetch                 # clone every source at its pinned commit
node scripts/corpus.mjs run                   # compare with the ledger; exit 1 when anything moved
node scripts/corpus.mjs run --no-babel        # native outputs only (seconds instead of minutes)
node scripts/corpus.mjs run --update          # accept the current outputs as the new ledger
node scripts/corpus.mjs show <source> <file> <task>
cargo bench --bench compile                   # wall time locally; CodSpeed counts instructions in CI
```

By default (and with `SOLID_COMPILER_PIPELINE=new`), `run` takes the rebuilt `transform` for
every module it implements and legacy for the rest; with `legacy`, legacy for every module; with
`both`, it also compiles each of those on legacy and throws on any difference,
which moves the cell. The ledger must hold under every pipeline. `SOLID_CORPUS_BOTH=1` adds the
`both` run to `__tests__/corpus.test.js` (one child process per source).

`run` needs a built binding (`pnpm run build`) and, for the Babel verdicts, a built
`@solidjs/babel-plugin`.

## Tasks

| Task                          | What it runs                                                                                          |
| ----------------------------- | ----------------------------------------------------------------------------------------------------- |
| `jsx/<mode>`                  | `transform()` alone: dom, dom-hydratable, dom-hydratable-dev, ssr, ssr-hydratable, universal, dynamic |
| `lazy`, `refresh`             | One napi pass alone                                                                                   |
| `server-fn/server`, `/client` | `transformDirectives()` on files that contain `"use server"`                                          |
| `vite/client-dev`, `vite/ssr` | The chain `@solidjs/vite-plugin` runs today: lazy → refresh → transform, with source maps             |

## Reading the ledger

Each file maps to `"<cell> <cell> … | <babel verdicts>"`, one cell per task in the order of the
ledger's `tasks` list:

- `-`: the task does not apply to the file.
- `<hash>`: the output's hash. `vite/*` cells add `/<hash>` for the source maps.
- `E:<hash>`: the compiler threw; the hash covers the message.

The Babel verdicts are one character per `jsx/*` task, comparing with `@solidjs/babel-plugin`
under the same options:

| Verdict | Meaning                                            |
| ------- | -------------------------------------------------- |
| `=`     | identical output                                   |
| `~`     | identical after the parity harness's normalization |
| `D`     | different                                          |
| `O`     | only the native compiler throws                    |
| `B`     | only Babel throws                                  |
| `E`     | both throw                                         |

A changed hash or verdict fails the gate. When the change is intended, run with `--update` and
review the ledger diff: a verdict that moves from `D` to `~` is progress; the reverse is a
regression.

## Adding a source

Add it to `sources.json` with its license and a pinned commit (`gh api repos/<owner>/<repo>`
gives both), then `fetch` and `run --update`. Only MIT, Apache-2.0, ISC, BSD or Unlicense code.
