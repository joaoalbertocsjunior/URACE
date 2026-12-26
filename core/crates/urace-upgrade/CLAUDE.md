# urace-upgrade

## Role
Two-phase upgrade launcher, candidate validator, evolution guard, updater, build attestation, trust root, canary harness, runtime integrity.

## Entry points
- src/lib.rs — module exports; exit codes documented in header.
- src/launcher.rs — Launcher, CandidateValidator, ActivationPointer; EXIT_REVALIDATE=75, EXIT_ONE_RETRY=76, EXIT_REVERTED.
- src/evolution_guard.rs — GovernanceVoteGate, MIN_GOVERNANCE_APPROVALS, MIN_WEIGHTED_APPROVAL_FRACTION.
- src/canary.rs — MultiNodeCanaryHarness, CanaryShard, reserve-ratio divergence check.
- src/candidate_manifest.rs — CandidateManifest, UpgradeScope.
- src/build_attestation.rs, src/trust_root.rs — BuilderTrustRoot, BuildAttestation.
- src/updater.rs, src/runtime_integrity.rs — on-disk updater, runtime integrity record.

## Local commands
cd core && cargo build -p urace-upgrade -j1
cd core && cargo test --lib -p urace-upgrade -j1

## Owned invariants
- Bicameral upgrade invariant: upgrade activation requires both governance approval (`GovernanceVoteGate::require_approved`) AND equity ratification for `EconomicsTouching`/`Constitutional` scopes (`EquityVetoRegistry::is_blocked`). `SecurityHotfix` bypasses the governance gate only; equity veto still applies. Canary shadow-shard runs for any candidate with `canary_epochs` set before the A/B pointer flips. Owned by `urace-upgrade/src/launcher.rs`.
- Two-phase upgrade: launcher validates candidate before activation. Exit 75 = re-validate; exit 76 = one retry. Never skip validation.

## Pitfalls
- Exit codes are load-bearing contract with supervisor; never change the numeric values.
- SecurityHotfix bypasses governance gate only — equity veto still applies; do not shortcut the veto check.
- Canary must run when `canary_epochs > 0` before pointer flip; a direct flip on such candidates violates invariant.
