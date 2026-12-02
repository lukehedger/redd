# Scoring Domain

`redd` turns a repository into one readiness score. This document defines the terms of that model and the invariants the scoring must keep. The code in `src/core/score.rs` and `src/core/tier.rs` is the source of truth. Where this document disagrees with it, this document is stale and must be fixed.

## Ubiquitous language

Use these terms exactly.

- **Criterion** - one rule a repo is scored against: an id, a `Level`, a check, an optional scope and a fix.
- **Level** - how strongly a criterion applies: MUST, MUST NOT, SHOULD, SHOULD NOT or MAY. It sets the weight.
- **Check** - the pure function that measures one criterion over a snapshot.
- **Snapshot** - the read-only, in-memory view of a repo that checks run over.
- **Outcome** - what a check returns: a result from `0.0` to `1.0`, or n/a, with evidence.
- **Evidence** - the files and lines an outcome points at.
- **Raw score** - the weighted average of all applicable results, from 0 to 100.
- **Score** - the raw score scaled by the cap and floored to an integer percentage.
- **Cap** - the ceiling failing MUSTs put on the score. The raw score is scaled into the range from 0 to the cap, not clamped at it.
- **Tier** - the band a score falls in: Ready, Steady or Not Yet.

## Invariants

Each invariant has a property test in `src/core/score.rs`.

| Invariant | Property |
|---|---|
| The score is an integer from 0 to 100 and the tier follows only from it. | `score_is_a_percentage_and_tier_follows_it` |
| A MUST result below 1.0 caps the score at 84, so the repo cannot be Ready. | `a_failing_must_blocks_the_top_tier` |
| A MUST result of 0.0, or three MUST results below 1.0, caps the score at 59. | `a_zeroed_or_third_failing_must_caps_at_59` |
| Raising any result never lowers the score. | `raising_a_result_never_lowers_the_score` |
| An n/a result has no effect on the score. | `na_results_do_not_count` |

Because a cap scales rather than clamps, fixing a failing criterion under a cap still raises the score. `fixes_under_a_cap_still_count` pins the cases a clamp used to flatten.
