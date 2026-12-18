<!-- Paste into your repo's AGENTS.md or CLAUDE.md -->
- Read and edit code with `codemap` (it saves most of the tokens and steps of reading whole files). Work in at most 4 tool calls:
  1. One call: `codemap map <every file involved>` (signatures + line ranges); add `&& codemap find <Name> src` for anything not named.
  2. One call: `codemap show <file> <Symbol>` for every body you must see, chained with `&&`. Never read whole source files.
  3. One call: all edits, chained with `&&`: `codemap add <file> --after <Symbol> <<'EOF' … EOF` for new code, `codemap replace <file> <Symbol> <<'EOF' … EOF` for a changed declaration (both refuse broken syntax).
  4. `codemap check .` (typecheck / cargo check errors only); fix and re-check if needed. Run the full test suite before merging.
