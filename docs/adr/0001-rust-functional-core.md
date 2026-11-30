# 1. Rust, with a functional core and imperative shell

Status: accepted

## Context

The spec requires `redd` to be read-only, offline, deterministic and fast (under 10 s on 100k LOC). It also has to score in the top tier on itself, which includes having a pure core.

## Decision

- Use Rust, shipped as a single static binary. The `ignore` crate gives correct `.gitignore` handling and `globset` gives brace globs (`**/*.{ts,py}`).
- `src/core` is pure. The shell reads the whole repo into an in-memory `Snapshot` (text files ≤ 1 MiB), and every check is a pure function over it.
- Only `.gitignore` files inside the repo are honoured. Global git config, `.git/info/exclude` and parent directories are ignored, so the same repo scores the same on every machine.
- Checks measure *presence*, and the evaluator inverts results for `NOT` levels. One check can then back both a positive and a negative criterion.
- If no criterion applies, the score is 0. Readiness is unproven, so a CI gate fails safe.

## Consequences

- Checks are easy to unit test without touching disk.
- Fixture repos that contain violations are generated at test time instead of committed. Otherwise `redd` would flag its own repo.
