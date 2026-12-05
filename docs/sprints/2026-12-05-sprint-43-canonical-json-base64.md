# Sprint 43 — Canonical JSON + base64 OSS swap

**Date:** 2026-12-05  
**Branch:** main

## Goals

Close G3 and G4: replace two hand-rolled crypto-adjacent helpers with battle-proven crates.

### G3 — `serde_json_canonicalize` replaces `canonical_sorted`

`signed_ledger.rs` has a hand-rolled BTreeMap walk that sorts keys but does not normalize
numbers per RFC 8785 / JCS (e.g. `1.0` vs `1`, `-0` vs `0`). An off-chain verifier using
a compliant JCS library would reject signatures the daemon produces.

- Add `serde_json_canonicalize = "1"` to workspace deps and `urace-ledger/Cargo.toml`.
- Replace `canonical()` and `canonical_sorted()` functions with a one-call wrapper:
  `serde_json_canonicalize::to_vec(value).unwrap_or_default()`.
- Remove the `canonical_sorted` dead code.
- Add a round-trip test with `1.0`, `-0.0`, and nested objects to prove compliance.

### G4 — `base64` crate replaces `base64_decode_std` + test `base64_encode`

`remote_assets.rs` has a 50-line hand-rolled base64 decoder used in asset verification,
and a matching hand-rolled encoder used only in tests.

- Add `base64 = { version = "0.22", features = ["alloc"] }` to workspace deps and
  `urace-artifacts/Cargo.toml`.
- Replace `base64_decode_std()` body with `base64::engine::general_purpose::STANDARD.decode(s)`.
- Replace test `base64_encode()` body with `base64::engine::general_purpose::STANDARD.encode(data)`.
- Remove the hand-rolled lookup-table logic.
