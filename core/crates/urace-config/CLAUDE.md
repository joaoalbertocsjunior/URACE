# urace-config

## Role
Shared config parameter types (ResilienceParams, executor params, PegConfig, BootstrapGovernanceConfig, auto-approval policy, etc.) accessible to all URACE leaf crates without introducing cycles on `urace`.

## Entry points
- src/lib.rs — leaf config types with serde defaults; exports `UNIT_FOR_CONFIG = 100_000_000`.
- src/auto_approval.rs — AutoApprovalDecision, AutoApprovalPolicy, AutoApprover.

## Local commands
cd core && cargo build -p urace-config -j1
cd core && cargo test --lib -p urace-config -j1

## Pitfalls
- Single source of truth for all tunables (per root CLAUDE.md). Never duplicate a config constant in another crate — import from here.
- `UNIT_FOR_CONFIG` mirrors `urace_economics::UNIT`; a compile-time equality assertion lives in `urace-economics` to enforce they agree. Do NOT change this value independently.
- Keep this crate a leaf — no dependencies on runtime crates. `urace/src/config.rs` owns the full `RuntimeConfig` that embeds these; it depends on this crate, not vice versa.
- All leaf types carry serde defaults; add `#[serde(default)]` on new fields to preserve backward compatibility with older state files.
