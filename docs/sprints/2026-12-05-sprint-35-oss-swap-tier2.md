# URACE Sprint 35 — OSS Swap Tier 2

**Sprint start:** 2026-12-05
**Objective:** Two targeted replacements from the Tier 2 OSS swap list.

---

## Items

| # | What | Crate | Files |
|---|------|-------|-------|
| 1 | Hand-rolled token-bucket per-peer rate limiter | `governor` (GCRA, keyed) | `urace-p2p/src/rate_limiter.rs` |
| 2 | Linear O(n×k) keyword scan in IntentCorpus | `regex` (compiled once, `RegexSet`) | `urace/src/intent.rs` |

`net_rate_limit.rs` (M67 sliding window) is intentionally left custom — the exact message-count window semantics differ from GCRA and are load-bearing for M67 enforcement.

---

## Item 1 — `governor` GCRA replaces token bucket

`governor::RateLimiter::dashmap(quota)` backs `PeerRateLimiter`. Public API surface preserved:
- `new()` / `with_params(capacity, refill_rate)` — maps to `Quota::per_second(refill).allow_burst(burst)`
- `check(&self, peer_id) -> RateLimitResult` — unchanged
- `check_cost(&self, peer_id, cost: f64) -> RateLimitResult` — cost rounded to `NonZeroU32`
- `remove(&self, peer_id)` — governor keyed limiters don't support removal; method becomes a no-op (only used in tests)
- `available_tokens()` — removed; not called in production code

GCRA is strictly superior to token bucket for burst control. One test (`rate_limited_result_has_correct_peer_id`) updated: `capacity=0.0` → clamp to 1, drain it first, then assert peer_id.

## Item 2 — `regex::RegexSet` replaces substring scan

`validate_task()` currently does `forbidden_keywords.iter().any(|k| text.contains(k))` — O(n×k) per call. Replace with:

```rust
let set = RegexSet::new(keywords.iter().map(|k| regex::escape(k)))?;
set.is_match(text)
```

`RegexSet` compiles all patterns once at corpus load time, matches in a single pass. `regex::escape()` preserves the existing case-insensitive substring semantics (non-regex keywords treated as literals).

---

## Definition of Done

1. `PeerRateLimiter` backed by `governor`; existing test suite updated for GCRA semantics.
2. `IntentCorpus::validate_task()` uses `RegexSet`; compiled at load time, not per call.
3. `cargo build` clean; all existing tests pass.
