# Sprint 270 — SPIFFE/SPIRE workload identity adapter (optional)

**Date:** 2026-12-13  **Closes:** G219  **Status:** Done

`urace-adapters/src/spiffe.rs` — `SpiffeIdentityAdapter` reads SPIFFE SVID from SPIFFE Workload API (`unix:///tmp/spire-agent/public/api.sock`) and exposes `get_identity() -> SpiffeIdentity`; `identity.backend: IdentityBackend { NativeKeypair | Spiffe }` added to `RuntimeConfig`; identity used to sign work requests when spiffe backend configured; `#[ignore]` test passes against live SPIRE when `SPIFFE_ENDPOINT` set; compiles as optional feature.
