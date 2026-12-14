# Sprint 316 — in-toto + TriggerChain supply chain bridge

**Date:** 2026-12-13  **Closes:** G207  **Status:** Done

Cycle 34 (Sprints 252–254) implemented in-toto style attestation in `urace-adapters/src/provenance_attestation.rs` (`AttestationGenerator`, `WorkAttestation`, `AttestationPredicate` with `materials: Vec<AttestationSubject>`) and Sigstore verification in `urace-adapters/src/sigstore_verifier.rs` (`SigstoreVerifier`, `SignedAttestation`). Sprint 290 adds `trigger_chain: Vec<String>` to `Goal`. These are bridged here.

`urace-adapters/src/provenance_attestation.rs` — `AttestationGenerator::generate()` gains an additional parameter `trigger_chain: &[String]`. Each element is added as a `material` entry in `AttestationPredicate.materials`: `AttestationSubject { name: event_id.clone(), digest: { "urace_event": sha256_hex(event_id) } }`. The `predicate.invocation` map gains `"trigger_chain_root": trigger_chain.first().cloned().unwrap_or_default()` and `"trigger_chain_depth": trigger_chain.len().to_string()`.

`urace-adapters/src/sigstore_verifier.rs` — `SignedAttestation` gains `trigger_chain_root: Option<String>` field, populated from the predicate invocation map during deserialization. `SigstoreVerifier::verify_bundle()` unchanged — the new field is metadata only.

`urace/src/runtime_loop/work_dispatch.rs` — when generating attestation for an accepted executor result, pass `goal.trigger_chain` to `AttestationGenerator::generate()`.

`urace-goals/src/goal.rs` — `supply_chain_materials() -> Vec<(String, String)>` convenience: returns `(event_id, sha256_hex)` pairs from `trigger_chain`.

Tests: `link_record_includes_trigger_chain_materials`; `attestation_trigger_chain_root_set`; `empty_chain_produces_valid_attestation`; `supply_chain_materials_matches_trigger_chain`.
