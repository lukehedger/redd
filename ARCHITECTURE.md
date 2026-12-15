# Architecture

This document defines where `redd`'s code lives and the rules that keep its structure intact. [SPEC.md](SPEC.md) defines what `redd` does. [DOMAIN.md](DOMAIN.md) defines the terms and invariants of scoring.

If a change genuinely needs a rule to change, update this document in the same change and give the reason.

## Functional core, imperative shell

`redd` is a functional core inside an imperative shell.

- **The core decides.** `src/core/` parses criteria, runs checks over an in-memory snapshot of the repo, and computes the score, caps and tier. It is pure: no file system, environment, process, network or printing, and no clock or randomness.
- **The shell does I/O.** `src/shell/` reads the arguments and the file system, builds the `Snapshot`, renders the report and sets the exit code.
- **The shell calls the core, never the reverse.** Nothing in `src/core/` imports `crate::shell`.

`redd` scores itself against these rules on every change, so a breach fails `make verify`.

## Anti-patterns

| Anti-pattern | Caught by |
|---|---|
| I/O or nondeterminism in the core | redd self-check |
| Core imports the shell | redd self-check |
| Scoring invariant changes | Property tests |

## Layout

- `src/core/criteria.rs` parses TOML criteria into `Criterion` values.
- `src/core/snapshot.rs` is the read-only view of the repo that checks run over.
- `src/core/checks/` holds one pure function per check, of type `Check`. `src/core/checks/mod.rs` registers each one in `REGISTRY`, sorted by name.
- `src/core/checks/lexer.rs` blanks comments and strings, so checks match code rather than text that mentions it.
- `src/core/report.rs` evaluates every criterion and orders the results. `src/core/score.rs` applies weights and caps. `src/core/tier.rs` maps a score to a tier.
- `src/shell/cli.rs` defines the arguments. `src/shell/fs.rs` walks the repo. `src/shell/progress.rs` draws the progress line on stderr. `src/shell/render.rs` writes text and JSON. `src/shell/mod.rs` wires them together, runs `evaluate_one` per criterion so it can report progress, and maps failures to exit codes.
- `criteria/default.toml` is the built-in criteria set, compiled into the binary.

## Rules

- **Criteria are data, checks are code.** A criterion names its check, level, scope and fix in TOML. A check knows nothing about levels or weights.
- **Checks measure presence.** A check returns how far the thing it looks for is present, from `0.0` to `1.0`, or n/a. The evaluator inverts the result for `NOT` levels. Never invert inside a check.
- **Every check is pure and tested in memory.** Test a check with `checks::testing::run` over an in-memory snapshot. End-to-end tests in `tests/cli.rs` write their fixture repos to temporary directories.
- **No committed violations.** `redd` scans its own repo, so a committed fixture with a secret, an I/O call in a core path or a lint suppression would fail the self-check. Build such fixtures at run time.
- **Output is deterministic.** Use `BTreeMap`, `BTreeSet` and sorted vectors, never a hash map's iteration order.
- **The JSON schema is versioned.** A breaking change to the JSON output bumps the major version of `SCHEMA_VERSION`.

## Adding a check

1. Write the check as a pure function in `src/core/checks/`, with unit tests.
2. Register it in `REGISTRY`.
3. Add the criterion that uses it to `criteria/default.toml`.
4. Update the criteria table in [SPEC.md](SPEC.md).
