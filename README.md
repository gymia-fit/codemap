# codemap

Token-cheap code navigation and editing for AI agents. Instead of reading whole files, an agent reads a map of
signatures with line ranges, looks at only the declarations it needs, and edits one declaration at a time.

Reads **TypeScript (.ts, .tsx), JavaScript (.js, .jsx, .mjs, .cjs)** and **Rust (.rs)** with tree-sitter. One small binary, no runtime needed.

## Install

    cargo install --git https://github.com/gymia-fit/codemap

or clone and `cargo build --release` (binary: `target/release/codemap`).

## Commands

Run from the repository root.

| Command | What it does |
|---|---|
| `codemap map <file\|dir>...` | Every declaration's signature with its line range |
| `codemap map --brief <dir>...` | One line per file with its declared names: an overview of a big tree |
| `codemap show <file> <Symbol>` | One declaration's code (`Class.method`, `Type.method` for Rust `impl` blocks) |
| `codemap find <Name> [dir]` | Where a name is declared and every line that references it |
| `codemap add <file> --after <Symbol>` | Insert code from stdin after a declaration, keeping indentation |
| `codemap replace <file> <Symbol>` | Replace one declaration with code from stdin |
| `codemap check [dir]` | `tsc --noEmit` (tsconfig.json) or `cargo check` (Cargo.toml), errors only, max 15 lines |

`add` and `replace` re-parse the file and refuse an edit that would break the syntax; the file is left unchanged.
The map also shows re-exports (`export * from …`), the props of components wrapped in `memo`/`forwardRef`,
the state type of `create<State>()` stores, and `describe`/`it`/`test` blocks with their line ranges.
Edits keep the file's line endings (CRLF files stay CRLF). `check` uses the project's own `node_modules/.bin/tsc` when present.

Directories are walked recursively, skipping `node_modules`, `target` and dot folders; `.d.ts` files are skipped.

Example:

    $ codemap map src/engine/color.ts
    ## src/engine/color.ts (486 lines)
    export type Hex = `#${string}`;  // L9-9
    export const hexToOklch = (hex: Hex): Oklch =>  // L31-44
    export const contrastRatio = (a: Hex, b: Hex): number =>  // L79-83
    ...

    $ codemap show src/engine/color.ts contrastRatio
    79	export const contrastRatio = (a: Hex, b: Hex): number => {
    80	  const la = relativeLuminance(a);
    ...

    $ codemap add src/engine/color.ts --after contrastRatio <<'EOF'
    export const isReadable = (a: Hex, b: Hex): boolean => contrastRatio(a, b) >= 4.5;
    EOF

## Using it with AI agents

Paste [AGENTS-snippet.md](AGENTS-snippet.md) into your repo's `AGENTS.md` or `CLAUDE.md`. It tells agents to work in at
most 4 tool calls: map, show, all edits at once, check. A harness that starts agents can save another model turn by
running `codemap map` itself and putting the result in the agent's prompt.

## Measured results

Tested with Claude Haiku on a 170-file React Native/TypeScript library (40k lines). Each setup ran on identical copies;
results were judged by hidden tests plus the project's own 601 tests. "Task tokens" = total minus the ~82k tokens
every agent pays to start.

| Work | Normal file tools | codemap |
|---|---|---|
| 6 edits in 1.1–1.3k-line files | ~66k task tokens, 11–13 tool calls, 53–55 s | ~16k (−76%), 4–5 calls, 35–53 s |
| 5 small edits | ~30k | ~15k |
| Bug fixes, cross-file rename, code questions | 32k | 31k (−5%), fewer calls, −17% time |

- A map of the whole `src` folder is 61k tokens; the files themselves are 482k.
- On a 1,714-file React Native app (1.8M tokens of source): full map 385k tokens (−79%), `--brief` overview 61k (−97%), in under 1 s.
- Every codemap run passed all hidden checks and all existing tests.
- Speed on 170 files: map 213 ms, find 25 ms, show 11 ms. `check` is as slow as `tsc` / `cargo check`.
- Each setup ran twice per round, so treat the percentages as directions, not guarantees.

## Development

    cargo test            # integration tests on tests/fixtures

## License

MIT
