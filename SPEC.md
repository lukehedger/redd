# redd — Spec

`redd` scores how ready a repository is for AI agents to work on it **safely and correctly at full autonomy**, with as little human input as possible.

Keywords MUST, MUST NOT, SHOULD, SHOULD NOT and MAY follow [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119).

## 1. Usage

```
redd <path> [options]
```

| Option | Meaning |
|---|---|
| `<path>` | Repo root to score. Defaults to `.`. |
| `--format text\|json` | Output format. Defaults to `text`. |
| `--criteria <file>` | Use this criteria set instead of the built-in one. |
| `--explain` | Show evidence and a fix hint for every criterion. |
| `--no-color` | Plain output. |

Exit codes: `0` success, whatever the score, `2` usage or config error, `3` internal error.

When stderr is a terminal and a run takes longer than 250 ms, `redd` shows a one-line progress indicator on stderr and erases it before printing the report. It never writes progress to stdout.

## 2. Guarantees

- MUST be read-only. It never changes, builds, installs or runs code in the target repo.
- MUST work offline. No network access.
- MUST be deterministic. The same repo, `redd` version and criteria set always give the same score.
- MUST respect `.gitignore` and skip vendored or generated paths (`node_modules`, `vendor`, `dist`, etc.).
- SHOULD finish in under 10 s on a 100k-LOC repo.

## 3. Criteria

An agent can work unsupervised only when it can check its own work and get the same result every time. The built-in set (`criteria/default.toml`) scores the two halves of that: the codebase and the agent harness.

| Criterion | Level | Passes when |
|---|---|---|
| `arch.functional-core` | MUST | A `core/`, `domain/` or `engine/` module exists and does no I/O. Awaiting anything counts as I/O, since a pure core has nothing to wait on. A `core/` folder under a UI folder such as `components/` is a group of components, not the core. |
| `arch.deterministic-core` | MUST NOT | The core reads a clock, a random source or an ID generator. |
| `arch.core-independent` | MUST NOT | The core imports first-party code from outside the core, including through tsconfig `paths` and `baseUrl` aliases. |
| `arch.boundaries-enforced` | SHOULD | A boundary tool declares dependency rules, or a Rust workspace enforces core/shell crate dependencies. |
| `docs.architecture` | MUST | `ARCHITECTURE.md` exists. |
| `docs.anti-patterns-checked` | SHOULD | Rows in an architecture table with a "Caught by" column name an automated check rather than Review. n/a if no such table has rows. |
| `docs.domain` | SHOULD | `DOMAIN.md` exists. |
| `docs.no-drift` | MUST | Every path and code-shaped identifier in a code span in `ARCHITECTURE.md` and `DOMAIN.md` exists in the repo. |
| `types.strict` | MUST | Every language in use is type-checked in strict mode. |
| `lint.no-suppressions` | MUST NOT | Source files switch off the linter or type checker inline without naming the rules and giving a reason in the tool's syntax. Blanket groups such as `clippy::all`, and `#[allow]`, `@ts-ignore` and `@ts-nocheck`, which cannot tell when they are stale, never count as justified. |
| `test.present` | MUST | Automated tests exist. |
| `test.property` | SHOULD | Property-based tests exist. |
| `test.mutation` | SHOULD | A mutation tool is configured or run by CI or a task file. |
| `test.no-retries` | MUST NOT | Tests or test config retry failing tests. |
| `verify.one-command` | MUST | One root command, such as `make verify`, runs lint and tests. |
| `ci.verify` | MUST | CI runs the tests on every pull request. |
| `ci.pinned-actions` | SHOULD | Every `uses:` in GitHub-style workflows is pinned to a full commit SHA. |
| `deps.lockfile` | SHOULD | Each package manifest has a committed lockfile. |
| `secrets.none` | MUST NOT | Credentials, tokens, private keys or `.env` files are committed. |
| `agents.instructions` | MUST | `AGENTS.md` or `CLAUDE.md` at the root names the verify command. |
| `agents.review-instructions` | SHOULD | AI review instructions reference `ARCHITECTURE.md`, `DOMAIN.md` or `AGENTS.md`. |
| `agents.single-source` | SHOULD NOT | Instruction files for different agents copy each other. |
| `agents.guardrails` | MUST | Committed harness config limits destructive actions with permission rules, hooks or a sandbox. |
| `agents.worktree-isolation` | SHOULD | Agents are made to work in a git worktree. |
| `agents.rules-owned` | SHOULD | CODEOWNERS assigns every agent instruction and harness config file to an owner. |

For `NOT` levels, "passes when" describes what the check detects, and the criterion passes when it is absent. Many checks give partial credit, such as the share of core files that do I/O. `--explain` shows the evidence behind each result.

Boundary enforcement recognizes dependency-cruiser, ESLint boundary or restricted-path rules, Biome restricted imports, import-linter contracts, depguard rules, and Rust workspaces with a core crate and inward path dependencies. A supported config with no detected rules earns 0.5. Review instructions earn 0.5 if present without a named document, and 1.0 if they name one. Anti-pattern rows with `Review` or an empty "Caught by" cell are reported as evidence.

Code checks read Rust, Go, Python, JavaScript and TypeScript, and the `<script>` blocks and Astro frontmatter of `.vue`, `.svelte` and `.astro` components. Generated files, such as `*.gen.ts` and files whose header says a tool wrote them, are skipped.

Each criterion is data, not code:

```toml
[[criterion]]
id        = "arch.functional-core"
level     = "MUST"   # MUST | MUST NOT | SHOULD | SHOULD NOT | MAY
title     = "Imperative shell / functional core"
statement = "Application MUST use the imperative shell/functional core pattern. All business logic and invariants live in the core, and the core does no I/O."
rationale = "Agents can change pure code and test it without side effects."
check     = "arch.functional_core"   # name of the check that evaluates it
applies   = ["**/*.{ts,py,go,rs}"]   # optional; if nothing matches, result is n/a
fix       = "Move I/O out of the core modules into shell adapters."
```

- `NOT` levels mean the same as their positive form, but a check passes when the thing is **absent**.
- Each check returns a `result` from `0.0` to `1.0` (partial credit is allowed, e.g. the share of core modules with no I/O), or `n/a`, plus `evidence` (file:line references).
- `n/a` criteria are left out of the score entirely.

## 4. Scoring

Weights:

| Level | Weight |
|---|---|
| MUST / MUST NOT | 5 |
| SHOULD / SHOULD NOT | 2 |
| MAY | 1 |

```
raw   = 100 × Σ(weight × result) / Σ(weight)     # over applicable criteria
score = floor(raw × cap / 100)
cap   = 84 if any MUST result < 1.0
        59 if ≥ 3 MUST results < 1.0, or any MUST result == 0.0
        100 otherwise
```

A cap scales the raw score into the range from 0 to the cap rather than clamping it. Repos under the same cap keep their distance from each other, and every fix still raises the score.

The output is **one integer percentage**. The tier comes only from that score.

A failed MUST caps the score, so a repo can never reach the top tier while any MUST fails, and three failing MUSTs or one at 0.0 keep it in Not Yet.

## 5. Tiers

| Score | Tier | Meaning |
|---|---|---|
| 85–100 | **Ready** | Agents can plan, change, check and ship on their own. Humans set direction only. |
| 60–84 | **Steady** | Agents are productive but need a human to review, unblock or approve at key points. |
| 0–59 | **Not Yet** | Unsupervised agents are likely to cause silent regressions or unsafe changes. Fix MUSTs first. |

## 6. Output

### Text (default)

```
redd ./my-repo

  82%  Steady

  ✗ MUST    arch.functional-core     0.60  I/O in core: src/core/billing.ts:41
  ✓ SHOULD  test.property            1.00
  – SHOULD  ci.pinned-actions         n/a
  ...

  Score capped at 84: 1 MUST failing.
  Top fixes by score gain:
    1. arch.functional-core  (+18)
```

- Failures are listed first, sorted by level and then by how much fixing them would add to the score.
- "Top fixes" lists up to 3 criteria, ranked by how much the score would rise if each one passed.

### JSON

```json
{
  "version": "2.0.0",
  "path": "/abs/path",
  "score": 82,
  "tier": "steady",
  "capped": { "at": 84, "reason": "1 MUST failing" },
  "criteria": [
    { "id": "arch.functional-core", "level": "MUST", "result": 0.6,
      "evidence": ["src/core/billing.ts:41"], "fix": "..." }
  ]
}
```

The JSON schema is versioned. Breaking changes MUST bump the major version.

## 7. Architecture of `redd` itself

`redd` follows its own rules:

- **Core** (pure): parses the criteria, evaluates checks over an in-memory file snapshot, and computes scores, caps and tiers.
- **Shell**: reads the CLI arguments and filesystem, builds the snapshot, and renders and prints the output.
- Every check is a pure function `(snapshot, criterion) → { result, evidence }`, tested with fixture repos.
- `redd .` run on its own repo MUST score in the top tier.

## 8. Out of scope (v1)

- Repo-level config, ignores or overrides. Every repo is scored against the same criteria.
- Auto-fixing.
- LLM-based judgement. Checks are static and deterministic.
- Remote repos or URLs. Clone the repo first.
- CI gating. `redd` is a one-off survey, so it exits `0` whatever the score.
