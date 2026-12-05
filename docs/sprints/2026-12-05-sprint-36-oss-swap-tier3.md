# URACE Sprint 36 — OSS Swap Tier 3

**Sprint start:** 2026-12-05
**Objective:** Two targeted improvements using existing or new OSS crates.

---

## Items

| # | What | Crate | Files |
|---|------|-------|-------|
| 1 | 4 manual `Display` impls for config enums use `serde_json` as a hack | `strum_macros::Display` + `EnumString` | `urace/src/config.rs` |
| 2 | Deterministic pseudo-jitter in `backoff_secs` (`attempt * 7 % 20`) | `rand` (already a workspace dep) | `urace/src/circuit_breaker.rs` |

---

## Item 1 — `strum` derives replace manual Display impls

The 4 config enum `Display` impls currently use `serde_json::to_string(self).trim_matches('"')` —
a serde round-trip just to get a string. This is fragile (depends on serde attribute order)
and allocates unnecessarily.

`strum_macros::Display` with `#[strum(serialize = "...")]` attributes renders the
canonical serialisation string directly at compile time.
`strum_macros::EnumString` adds `FromStr` for free, enabling round-trip parsing without serde.

## Item 2 — Real random jitter in circuit breaker backoff

`backoff_secs()` applies `attempt * 7 % 20` seconds of jitter — deterministic,
so all breakers on the same attempt count back off for the same duration.
Under a fleet-wide disruption this causes a thundering-herd retry wave.

Replace with `rand::thread_rng().gen_range(0..20u64)` — true jitter, same distribution,
eliminates correlated retry storms.

---

## Definition of Done

1. `NetworkMode`, `Effort`, `EvolutionMode`, `LogLevel` derive `strum_macros::Display`
   and `strum_macros::EnumString`; 4 hand-written `Display` impls removed.
2. `backoff_secs()` jitter uses `rand::thread_rng().gen_range(0..20u64)`.
3. `cargo build` clean; all existing tests pass.
