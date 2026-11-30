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
| `--min <pct\|tier>` | Exit non-zero below this score or tier. For CI. |
| `--criteria <file>` | Use this criteria set instead of the built-in one. |
| `--explain` | Show evidence and a fix hint for every criterion. |
| `--no-color` | Plain output. |

Exit codes: `0` success, `1` below `--min`, `2` usage or config error, `3` internal error.

## 2. Guarantees

- MUST be read-only. It never changes, builds, installs or runs code in the target repo.
- MUST work offline. No network access.
- MUST be deterministic. The same repo, `redd` version and criteria set always give the same score.
- MUST respect `.gitignore` and skip vendored or generated paths (`node_modules`, `vendor`, `dist`, etc.).
- SHOULD finish in under 10 s on a 100k-LOC repo.

## 3. Criteria

The precise criteria will be supplied later. Each criterion is data, not code:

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
score = floor(min(raw, cap))
cap   = 84 if any MUST result < 1.0
        59 if ≥ 3 MUST results < 1.0, or any MUST result == 0.0
        100 otherwise
```

The output is **one integer percentage**. The tier comes only from that score.

A failed MUST caps the score, so a repo can never reach the top tier while any MUST fails.

## 5. Tiers

| Score | Tier | Meaning |
|---|---|---|
| 85–100 | **Life's a Ship** | Agents can plan, change, check and ship on their own. Humans set direction only. |
| 60–84 | **Review Me More** | Agents are productive but need a human to review, unblock or approve at key points. |
| 0–59 | **Who Needs Tests** | Unsupervised agents are likely to cause silent regressions or unsafe changes. Fix MUSTs first. |

## 6. Output

### Text (default)

```
redd ./my-repo

  72%  Review Me More

  ✗ MUST    arch.functional-core     0.60  I/O in core: src/core/billing.ts:41
  ✓ SHOULD  test.fast-suite          1.00
  – MAY     docs.adr                 n/a
  ...

  Score capped at 84: 1 MUST failing.
  Top fixes by score gain:
    1. arch.functional-core  (+11)
```

- Failures are listed first, sorted by level and then by how much fixing them would add to the score.
- "Top fixes" lists up to 3 criteria, ranked by how much the score would rise if each one passed.

### JSON

```json
{
  "version": "1.0.0",
  "path": "/abs/path",
  "score": 72,
  "tier": "review-me-more",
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
