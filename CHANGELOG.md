# Changelog

All notable changes to URACE are documented in this file.
Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Versioning: [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

#### Phase 0 — Hardening
- **H1** — `AuthorizationDecision::is_allow_fresh(now_epoch)` + `EpochSource` trait in unattended loop; stale decisions no longer accepted
- **H2** — Per-tick concurrent-dispatch semaphore + sandbox sweeper in `UnattendedLoop`; orphaned `.urace/sandboxes/` cleaned up automatically
- **H3** — `mutation_gate` now fails closed when no summary found (was silently scoring 1.0)
- **H4** — Solo-noop executor gated behind `noop-fallback` cargo feature; disabled in production builds
- **H5** — `PanicShield` with `catch_unwind` + consecutive-panic counter in `urace-runtime`
- **H6** — `BudgetedExecutor::budgeted()` free function (idempotent); every executor path enforces `RuntimeBudget`

#### Phase 1 — Keystone quality gate
- **K1** — `TestBasedAcceptanceGate` replaces `AlwaysPassGate`; `SpecSynthesiser::with_sandbox()` runs real `cargo test` in sandbox
- **K2** — `AdversarialResult` enum + `run_adversarial()` in `RefineLoop`; K2 adversarial defender/attacker pair wired
- **K3** — `RagEntry::test_body` + `RegressionSuite::materialise()` for regression-suite curation
- **K4** — `CoverageGate` runs `cargo llvm-cov`, rejects regressions on per-file and overall coverage
- **K5** — `BenchmarkGate` via criterion snapshots and Welch's t-test

#### Phase 2 — Orthogonal quality gates
- **Q1** — `urace-proptest-gate`: property-based testing via proptest; auto-generates harnesses for public functions
- **Q2** — `urace-fuzz-gate`: bounded cargo-fuzz harness with `max_total_time` budget
- **Q3** — `urace-semdiff-gate`: tree-sitter semantic-diff gate with risk scoring (Rust)
- **Q4** — `urace-lints` dylint pack with 4 URACE invariant lints; `ClippyGate` wired
- **Q5** — `SemverGate` via `cargo semver-checks`; rejects API breakage
- **Q6** — `SecurityGate` via `cargo audit` + `cargo deny check licenses`; GPL/AGPL blocklist
- **Q7** — `DocGate` checking `///`-doc coverage and broken intra-doc links
- **Q8** — `SoundnessGate` detecting unsafe/concurrency and running miri/loom

#### Phase 3 — Multi-signal consensus and determinism
- **M1** — `ConsensusScorer` (N-of-M odd voting, min 3); exported as `EnsembleVerdict`
- **M2** — `ReplayHarness` + `ReplayRecorder`; SHA-256 output hash verification
- **M3** — `insta` snapshot tests for CLI help, audit log format, reserve dashboard
- **M4** — `urace-spec-dsl`: nom 7 parser for `require/forbid/assert/benchmark/coverage/example` DSL

#### Phase 4 — Ledger as priced artifact store
- **L1** — `PersistentRagIndex` (sled + WAL, crash-safe); `WalWriter` with CBOR length-prefixed records
- **L2** — `FastEmbedder` using fastembed BGE-small-en-v1.5 (384-dim), cached in `~/.urace/models/`
- **L3** — `DryRunLedger`: captures mint intent without touching `TokenLedger`; exports JSONL
- **L4** — `CostAccounting`: daily USD budget enforcer with `ClaimProjection`
- **L5** — `ProvenanceSigner`: Ed25519 SLSA-3 signed claim provenance

#### Phase 5 — Observability and audit
- **O1** — Prometheus 9-series metrics registry + optional OTLP gRPC exporter (`init_otel`)
- **O2** — HMAC audit-chain completion: every mutation signed
- **O3** — `/healthz`, `/readyz`, `/metrics` HTTP endpoints
- **O4** — `urace status` + `urace explain <claim>` CLI commands

#### Phase 6 — Runtime loop + CLI/HITL surface
- **W1** — All Phase 0–5 gates wired into `UnattendedLoop`; `SpecSynthesiser::new_with_rag()` + `run_adversarial()` added
- **W2** — Rich CLI surface: `improve`, `explain`, `replay`, `review` commands
- **W3** — Solo dashboard HITL: `claim_detail`, `claim_diff`, `claim_approve`, `claim_reject`, `claim_replay` with CSRF

#### Phase 7 — Network upgrades
- **N1** — `build_transport()`: QUIC-v1 preferred, TCP fallback via libp2p; `UraceP2pConfig`
- **N2** — FROST-Ed25519 threshold attestations: `ThresholdPolicy`, `SignedAttestation`, `SigningSession`
- **N3** — `RegressionGossipIngestor`: attestation + rate-limit + syntax validation; quarantine soak epoch
- **N4** — `FederatedRagHandler`: Ed25519-authenticated top-k queries, k ≤ 50, teaser ≤ 200B
- **N5** — `ReputationLedger`: score ∈ [0,1], decay, slash, ban
- **N6** — `DisputeArena`: windowed fisherman challenges with stake
- **N7** — `NatConfig`: AutoNAT + DCUtR + circuit relay; `BandwidthGuard` self-throttle

#### Phase 8 — Integration tests
- **E1** — Solo end-to-end: mock executor drives `SpecSynthesiser` through full acceptance loop
- **E2** — Two-node: FROST attestation + gossip + reputation + dispute in-process
- **E3** — Chaos harness: `urace-chaos` ChaosShim injecting partition/latency/drop

#### Phase 9 — Release engineering
- **R1** — `build.rs` generates per-subcommand man pages via `clap_mangen`; `cargo xtask install-man`
- **R2** — Three tutorial examples: `rust_library`, `node_service`, `polyglot_monorepo`
- **R3** — Reproducible release: CycloneDX SBOM + SLSA-3 provenance + Ed25519 signatures

[Unreleased]: https://github.com/urace/urace/compare/v0.0.1...HEAD
