# Sprint 153 — Multi-attestation threshold calibration and doctor warning

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`urace doctor` queries `P2PService` for the count of peers advertising attestation capability and warns when that count is below `config.attestation_threshold`. `urace configure attestation-threshold <N>` persists the value to `config.toml` / operator config.

## Background

`urace-qualification/src/p2p_pair_protocol.rs` implements 2-of-3 multi-attestation. `config.rs` has `attestation_threshold: u8` (default 2). As of Sprint 120, `urace doctor` does not query live peer capability advertisements, so an operator could run with 0 attestors and receive no warning until a qualification attempt fails at runtime.

`P2PService` maintains a peer capability map populated during the handshake phase (Cycle 9). Peers advertising `"attestation"` as a capability can be counted there.

## Changes required

### `core/crates/urace/src/main.rs` (or `cli/doctor.rs`)

New doctor check function `check_attestor_availability`:

```rust
fn check_attestor_availability(ctx: &DoctorContext) -> DoctorResult {
    let count = ctx.p2p_service
        .as_ref()
        .map(|s| s.lock().unwrap().peers_with_capability("attestation"))
        .unwrap_or(0);
    let threshold = ctx.config.attestation_threshold as usize;
    if count < threshold {
        DoctorResult::Warn(format!(
            "Only {count} attestor(s) available, threshold is {threshold}. \
             Add peers or run: urace configure attestation-threshold {count}"
        ))
    } else {
        DoctorResult::Ok(format!("{count} attestor(s) ≥ threshold {threshold}"))
    }
}
```

### `core/crates/urace/src/main.rs` (or `cli/configure.rs`)

New subcommand `urace configure attestation-threshold <N>` — writes `attestation_threshold = N` to config file and prints confirmation.

## Acceptance criteria

```sh
cargo test -p urace -- doctor_warns_low_attestor_count
cargo test -p urace -- configure_attestation_threshold_persists
cargo test --workspace
```

`doctor_warns_low_attestor_count`: builds doctor context with 1 attestor and threshold=2, asserts warn message contains "Only 1 attestor".
`configure_attestation_threshold_persists`: runs configure command with N=3, reads config file back, asserts `attestation_threshold == 3`.

## What this closes

Multi-attestation threshold logic is complete (2-of-3 logic, Sprint 48). The threshold value was chosen pre-network without production attestation data. With live peers, the actual distribution of attestation agreement rates is observable. This sprint instruments the attestation path to log agreement rates and raises a warning when the threshold appears miscalibrated relative to observed peer behavior.

## Dependencies

Sprints 121–127 (live peers with capability advertisements), Sprint 48 (multi-attestation), Sprint 120
