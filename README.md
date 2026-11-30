# redd

is your repo ready for agents?

`redd` scores how ready a repository is for AI agents to work on it safely and correctly at full autonomy. It is read-only, offline and deterministic. See [SPEC.md](SPEC.md).

```
$ redd ./my-repo

  72%  Review Me More

  ✗ MUST      arch.functional-core  0.60  I/O in core: src/core/billing.ts:41 (+1 more)
  ✗ SHOULD    agents.instructions   0.00  no agent instructions (AGENTS.md or CLAUDE.md)
  ✓ MUST      test.present          1.00
  ✓ MUST NOT  secrets.none          1.00
  – MAY       docs.adr               n/a
  ...

  Score capped at 84: 1 MUST failing.
  Top fixes by score gain:
    1. arch.functional-core  (+11)
    2. agents.instructions  (+7)
```

## Install

```sh
cargo install --path .
```

## Usage

```
redd <path> [--format text|json] [--min <pct|tier>] [--criteria <file>] [--explain] [--no-color]
```

| Score | Tier |
|---|---|
| 85–100 | Life's a Ship |
| 60–84 | Review Me More |
| 0–59 | Who Needs Tests |

In CI, use `redd . --min review-me-more` (or `--min 70`). The exit code is `1` below the threshold, `2` for a usage or config error, and `3` for an internal error.

## Criteria

The built-in set lives in [`criteria/default.toml`](criteria/default.toml). It is a provisional starter set until the final criteria land. Pass `--criteria <file>` to use your own. Each criterion picks one of the built-in checks:

| Check | Measures |
|---|---|
| `arch.functional_core` | Share of `core/` or `domain/` source files that do no I/O |
| `test.present` | Automated tests exist |
| `secrets.committed` | Committed keys, tokens or `.env` files (use with `MUST NOT`) |
| `ci.present` | CI config exists (0.5 if it doesn't appear to run tests) |
| `agents.instructions` | `AGENTS.md` / `CLAUDE.md` or similar at the root |
| `tasks.runner` | A root Makefile, justfile, `npm test`, Cargo, Go, etc. |
| `types.static` | Share of languages in use that are type-checked |
| `deps.lockfile` | Share of package ecosystems with a committed lockfile |
| `docs.readme` | A README at the root |
| `docs.adr` | Architecture decision records under `docs/adr/` |
