# Sprint 252 — in-toto attestation generator for all executor results

**Date:** 2026-12-13  **Closes:** G198  **Status:** Done

`urace-qualification/src/intoto_attestation.rs` — `InTotoLink` matching in-toto link schema; `generate_link(request, result)` computes SHA-256 of all output artifacts as `products`, baseline commit hash as `materials`, executor call as `command`, logs as `byproducts`; serialized as JSONL signed with operator Ed25519 key; `openhands_adapter.rs` and `native_executor.rs` both attach InTotoLink to ExecutionResult.evidence as `CryptographicAttestation`; test `intoto_attestation` verifies material/product hashes and signing.
