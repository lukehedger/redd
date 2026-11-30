# redd

is your repo ready for agents?

`redd` scores how ready a repository is for AI agents to work on it safely and correctly at full autonomy. It is read-only, offline and deterministic. See [SPEC.md](SPEC.md).

```
$ redd ./my-repo

  72%  Steady

  ✗ MUST      arch.functional-core  0.60  I/O in core: src/core/billing.ts:41 (+1 more)
  ✗ SHOULD    test.property         0.00  no property-based tests
  ✓ MUST      test.present          1.00
  ✓ MUST NOT  secrets.none          1.00
  – SHOULD    ci.pinned-actions      n/a
  ...

  Score capped at 84: 1 MUST failing.
  Top fixes by score gain:
    1. arch.functional-core  (+11)
    2. test.property  (+4)
```

## Install

```sh
cargo install --path .
```

## Usage

```
redd <path> [--format text|json] [--criteria <file>] [--explain] [--no-color]
```

| Score | Tier |
|---|---|
| 85–100 | Ready |
| 60–84 | Steady |
| 0–59 | Not Yet |

`redd` is a survey, not a CI gate, so it exits `0` whatever the score. The exit code is `2` for a usage or config error and `3` for an internal error.

## Criteria

The built-in set lives in [`criteria/default.toml`](criteria/default.toml) and covers the codebase (architecture and verification) and the agent harness. [SPEC.md §3](SPEC.md#3-criteria) lists every criterion. Pass `--criteria <file>` to use your own. Each criterion picks one of the built-in checks:

| Check | Measures |
|---|---|
| `arch.functional_core` | Share of `core/`, `domain/` or `engine/` source files that do no I/O, including `await` |
| `arch.nondeterminism` | Share of core files that read a clock, randomness or an ID generator |
| `arch.outward_imports` | Share of core files that import first-party code from outside the core, resolving tsconfig aliases |
| `docs.architecture` | `ARCHITECTURE.md` at the root or in `docs/` |
| `docs.domain` | `DOMAIN.md` at the root or in `docs/` |
| `docs.drift` | Share of code references in those docs that still resolve |
| `types.strict` | Share of languages in use that are type-checked in strict mode |
| `lint.suppressions` | Share of source files with inline lint or type-check suppressions |
| `test.present` | Automated tests exist |
| `test.property` | Property-based tests are used (0.5 if only declared) |
| `test.mutation` | A mutation tool is configured or run by CI or a task file |
| `test.retries` | Tests or test config retry failing tests |
| `tasks.verify` | A root verify command that runs lint and tests (0.5 if only one) |
| `ci.verify` | CI runs tests on pull requests (0.5 if only one of the two) |
| `ci.pinned_actions` | Share of `uses:` references pinned to a commit SHA |
| `deps.lockfile` | Share of package ecosystems with a committed lockfile |
| `secrets.committed` | Committed keys, tokens or `.env` files |
| `agents.instructions` | Root `AGENTS.md` / `CLAUDE.md` that names the verify command |
| `agents.duplication` | Share of agent instruction files that copy another one |
| `agents.guardrails` | Committed Claude Code or Codex config that limits destructive actions |
| `agents.worktree` | Agents isolated in worktrees (0.5 if only configured or advised) |
| `agents.rules_owned` | Share of agent rule files that CODEOWNERS assigns an owner |
