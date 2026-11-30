# AGENTS.md

`redd` scores how ready a repo is for AI agents. `SPEC.md` is the source of truth; read it before changing behaviour.

## Commands

- Build: `cargo build`
- Test: `cargo test` (unit tests in `src/`, end-to-end tests in `tests/cli.rs`)
- Lint: `cargo clippy --all-targets -- -D warnings`
- Format: `cargo fmt`
- Self-check: `cargo run -- . --min lifes-a-ship` must pass (SPEC §7)

## Layout

- `src/core/` is the **functional core**. It is pure: no `std::fs`, `std::env`, `std::io`, `std::process`, no printing. `redd` checks this about itself, so a violation fails CI.
  - `criteria.rs` parses TOML criteria; `score.rs` does weights, caps and floor; `tier.rs` does tiers and `--min`; `report.rs` evaluates and orders results.
  - `checks/` has one pure function per check: `(snapshot, criterion) → Outcome`. Register new checks in `checks/mod.rs` (`REGISTRY`, kept sorted).
- `src/shell/` is the **imperative shell**: CLI (`cli.rs`), filesystem walk (`fs.rs`), rendering (`render.rs`), exit codes (`mod.rs`).
- `criteria/default.toml` is the built-in criteria set, compiled in with `include_str!`.

## Conventions

- Checks measure how far the described thing is *present* (`1.0` = fully present). The evaluator inverts results for `NOT` levels. Don't invert inside a check.
- Test checks with in-memory snapshots (`checks::testing::run`). End-to-end fixtures are written to temp dirs at test time. Never commit fixture files containing secrets or I/O-in-core, because `redd` scans its own repo. Build fake secrets at runtime (e.g. `format!("{}{}", "AKIA", ...)`).
- Output must stay deterministic: use `BTreeMap` and sorted `Vec`s, never `HashMap` iteration order.
- The JSON schema version is `render::SCHEMA_VERSION`. Breaking changes bump its major version.
