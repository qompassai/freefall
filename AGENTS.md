# freefall

Freefall — gated screen-actuation core + CLI: a clean-room adaptation of the freefall mechanism set (line command grammar, four-mode actuation ladder, pure per-command gate). Rung 1: core + CLI; the MCP server surface is a pre-designed second rung.

## Agent state

- `.agents/` — content lane (`.agents/lane`), roadmap (`.agents/roadmap.md`), memory (`.agents/memory/`; start at `.agents/memory/INDEX.md`).
- bloch: the memory index regenerates with `bloch . --update-memory`; generated files (`bloch-last.json`, `bloch-summary.md`) are gitignored, never committed.

## Skills

Estate-wide skills stay central (gunsmith census; the org skills repo is the served set's source). `.agents/skills/` is the repo-scoped discovery slot and ships empty by design — see `.agents/skills/README.md`.
