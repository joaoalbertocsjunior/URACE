# Sprint 253 — Sigstore verifier integration

**Date:** 2026-12-13  **Closes:** G199  **Status:** Done

`urace-qualification/src/sigstore_verifier.rs` — `SigstoreVerifier::verify(link)` returns `Verified | InvalidSignature | TransparencyLogMismatch`; online mode POSTs to Sigstore rekor API; offline mode verifies Ed25519 signature against `state/operator.pub`; configurable via `config.provenance.sigstore_mode`; `evidence_admissibility.rs` downgrades `CryptographicAttestation` to `ExecutorClaimOnly` on `InvalidSignature`; test `sigstore_verifier` verifies valid link accepted and fabricated link rejected.
