# AGENTS.md

`redd` scores how ready a repo is for AI agents.

Read these before you change behaviour or structure. They are the source of truth, so this file does not repeat them:

- [SPEC.md](SPEC.md) - what `redd` does: usage, guarantees, criteria, scoring and output.
- [ARCHITECTURE.md](ARCHITECTURE.md) - the functional core and imperative shell, the layout and the rules for checks.
- [DOMAIN.md](DOMAIN.md) - the scoring terms and invariants.

## Commands

- Verify: `make verify` runs format, lint and tests, including the self-check that `redd` scores Ready on its own repo. Run it before you hand over a change and fix what it reports.
- Mutation tests: `make mutants` mutates the whole core. It is slow, so run it when you change `src/core/` and add tests until no new mutant survives.
- Format: `cargo fmt`
