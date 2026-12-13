# URACE — Claude Code Session Guide

Governance-first P2P runtime for autonomous product improvement via AI executors.
NOT a coding agent, LLM framework, workflow engine, IAM system, or sandbox.

---

## Sprint execution order note

Sprint 312 (`urace-config` shared crate) is numbered in Cycle 46 but **must be merged immediately after Sprint 287** (end of Cycle 41) and before Cycle 43 begins. It unblocks Sprints 298, 300, 305, 307 which reference types it defines. The `cycle-41-gate` CI job includes an advisory check for it.

---

## Hard invariants — read before touching anything

- **§62z / Authority boundary** — no automated path takes a qualifying action (spend, transfer, goal creation) without a confirmation gate. `urace-authority::authority` owns this. Reserved phrases (`override authority`, `bypass authority`, `ignore authority`) trigger hard rejection. Outcomes: `AUTONOMOUSLY_AUTHORIZED` / `DENIED` / `REQUIRES_AUTHORITATIVE_DECISION` / `UNRESOLVED` (treat as DENIED).
- **Financial scope exemption** — scopes `settlement` and `financial` require `financial_operations` delegation even under `Autonomy::Full`; they never use the Full-autonomy fast-path. To add a new financial operation: (1) add to `scope_required_authorities()`, (2) add to `classify_operation()`, (3) add `is_financial_scope()` guard.
- **Append-only ledger** — rows in `*_journal*` / `*_ledger*` JSONL files are never deleted or mutated after write. All writes via HMAC-chained append in `journal.rs`.
- **No silent swallowing** — bare `unwrap()` / `expect()` without context is forbidden in financial, signing, and authority paths. Failures must surface.
- **No secrets in source** — no hardcoded keys, tokens, or credentials anywhere.
- **State files are gitignored** — never commit `state/state.json`, `state/*.jsonl`, `*.key`.
- **RegistrationTimeLock** — any code that records a `BUNDLE_REPLICA_REGISTERED` event must call `CartelGuard::register_chunk()`. Any withdrawal must call `CartelGuard::withdraw_chunk()`. Omitting these silently re-opens the register/withdraw timing evasion.
- **Settlement fingerprint** — `SettlementConfigGuard` persists a hash of the active rail + addresses + Lightning key fingerprint to `state/settlement_config.fingerprint`. A mismatch on startup causes `LoopContext::new()` to return `Err`. Delete the file to acknowledge a legitimate config change. Never auto-delete it in code.
- **Two-phase upgrade** — exit code 75 = re-validate, 76 = one retry. Never bypass the validation path in `launcher.rs`.
- **Implement = document same PR** — never document a feature not implemented in the same change. Constants from a single source-of-truth module. This rule includes CLAUDE.md: update it in the same PR that adds, removes, or changes any invariant listed here.

---

## Repository layout

| Path | Contents |
|---|---|
| `core/crates/` | All Rust crates — one crate per layer |
| `core/crates/urace/` | Main binary + runtime loop (`src/main.rs`, `src/runtime_loop.rs`) |
| `exchange/` | JSONL feature ledger + EVM token contract stub |
| `docs/` | Spec, economy, security model |

## Layer map

| Layer | Crate | Key files |
|---|---|---|
| Identity / crypto | `urace-identity`, `urace-crypto` | `key_lifecycle.rs` `crypto_wallet.rs` |
| Ledger / financial | `urace-ledger` | `journal.rs` `credit_ledger.rs` `ledger_reputation.rs` |
| Authority | `urace-authority` | `authority.rs` |
| P2P / network | `urace-p2p`, `urace-p2p-analysis` | `kademlia.rs` `cartel_guard.rs` `sybil_gate.rs` `replay_guard.rs` `peer_task_router.rs` |
| Execution | `urace-executor` | `lib.rs` `seccomp.rs` |
| Cost / economics | `urace-cost`, `urace-benchmarking` | `cost_tracker.rs` `cost_model.rs` `cost_savings.rs` |
| Settlement | `urace-settlement` | `settlement_manager.rs` `config_guard.rs` |
| Work market | `urace-work` | `work_market.rs` |
| Runtime loop | `urace` | `runtime_loop.rs` `config.rs` |
| MCP server | `urace-mcp` | `server.rs` `tools.rs` — gated by `mcp` Cargo feature (default on); `is_qualifying_mcp_tool()` / `authority_scope_for_tool()` are the §62z tool surface classifiers |
| Adapter interfaces | `urace-adapters` | `temporal.rs` `policy.rs` `provenance.rs` `p2p_transport.rs` `settlement.rs` `inference.rs` — Tier 2/3 optional adapters, all off by default (`default = []`) |

---

## Build and test

```sh
cd core
cargo build                              # build all crates
cargo test -p urace --                  # fast unit tests for main runtime
cargo test                              # full workspace test suite
```

Never use `run_in_background` for cargo test — output must stream synchronously.

---

## Settlement rails

Settlement fires: `handle_mint_signal()` → §62z authority check (scope `"settlement"`, requires `financial_operations` delegation) → `maybe_auto_settle()`. If authority denies, settlement is skipped for that cycle.

| Rail | Config / env required | Behavior without keys |
|---|---|---|
| `mesh_llm_passthrough` | `executor_endpoint` in operator config | Sends via local executor mesh |
| `managed_lightning` (default) | `STRIKE_API_KEY` or `VOLTAGE_API_KEY` env var | Falls back to internal-only |
| `evm` | `evm_rpc_url` + `evm_contract_address` in operator config | Returns `rpc_error` |
| `none` | — | Tokens accumulate internally only |

**Tokens earned internally are non-transferable until a settlement rail is configured.**

---

## Economics

`UNIT = 10^8 UCR`. Peer cap: 50 UNIT per peer_id (not per person — sybil deterrent is collateral staking, not identity). Mint on qualified acceptance only (`score_delta > 0`). EVM settlement is a stub — no live Polygon RPC by default.

URACE achieves up to ~50% cost savings under P2P cache-optimal conditions (60–75% cache hit rate). Savings require P2P routing — standalone mode has no cost-reduction mechanism. The savings baseline is computed from the compiled pricing table (not caller-supplied), making it tamper-resistant. The 30% floor is CI-enforced on model-formula data.

---

## Known security gaps

### Open — economic deterrent applied; structural fix requires live network

| Gap | Location | Deterrent in place | Structural fix needed |
|-----|----------|--------------------|-----------------------|
| Cross-node distributed sybil | `sybil_gate.rs` | Collateral-gated admission (`check_and_record_collateral`; `KademliaTable::with_min_collateral`) | DHT-backed shared subnet registry |
| Peer cap circumvention (N identities) | `credit_ledger.rs` | Collateral staking (same mechanism) | Sybil-resistant identity layer |

### Closed — do not regress

| Gap | Location | How it was closed |
|-----|----------|-------------------|
| Cartel timing evasion | `cartel_guard.rs` | `RegistrationTimeLock`: 300 s before a registration counts in cartel checks |
| Settlement rail substitution | `settlement_manager.rs` `authority.rs` | §62z financial gate + `SettlementConfigGuard` startup fingerprint |
| EVM nonce=0 footgun | `evm.rs` `chain_anchor.rs` | `build_signed_erc20_tx_raw` now takes explicit `nonce`/`chain_id`/`gas_price_gwei` params; `ChainAnchorAdapter` seeds nonce from chain via `EvmSettlementAdapter` |
| Fake savings baseline | `cost_tracker.rs` | `record_call_with_baseline` computes `direct_usd` from pricing table; caller hint only used for unknown models |
| Non-Linux sandbox silent skip | `lib.rs` | `assert_sandbox_active(result, require_seccomp)` added; use `require_seccomp: cfg!(target_os = "linux")` at ledger admission |
| Journal integrity unverified at read | `state_reader.rs` | `seq_monotonic` field on `CostTotals`/`CreditTotals`; gap in seq numbers signals tampering |
| G-11: MCP tools without per-tool §62z scope | `urace-mcp/src/server.rs` | `authority_scope_for_tool()` in `tools.rs` maps each mutating tool to its correct scope (`financial`, `runtime`, `implementation`, `documentation`); `server.rs` uses it instead of a hardcoded `"implementation"` fallback |
| G66: Gossip cache unreachable in dispatch | `work_dispatch.rs` | Step 0b remote gossip-cache lookup added before P2P bid routing (Sprint 107) |
| G67: No end-to-end value chain proof | `runtime_loop/mod.rs` | `full_value_chain_smoke` test: plan→requeue→accept→register→cache-hit (Sprint 108) |
| G68: Cross-node gossip borrow not tested | `runtime_loop/mod.rs` | `two_node_gossip_borrow_cycle` test: Node A gossips → Node B dispatch cache hit (Sprint 109) |
| G69: Settlement proof is mock-only | `urace-settlement/tests/live_settlement.rs` | `live_lightning_settle_real_api` — env-gated Strike sandbox test; see `docs/SETTLEMENT_LIVE_TEST.md` (Sprint 110) |
| G70: No real executor runbook | `scripts/real_executor_test.sh` | Human-runnable proof script; see `docs/REAL_EXECUTOR.md` (Sprint 111) |
| G71: No demo artifact | `scripts/demo.sh` | One-command demo: two runs showing cache-hit savings (Sprint 112) |
| G72: New gates not in CI | `.github/workflows/release-gate.yml` | `full_value_chain_smoke` (Tier 1) + `two_node_gossip_borrow_cycle` (Tier 2) added (Sprints 108–109) |
| G73: No 1000-cycle stability proof | `tests/stability_1000_cycles.rs` | 1000-cycle integration test: WorkMarket + CostLedger + GoalStore; Tier 3 CI gate (Sprint 114) |
| G74: Savings/cache metrics not in `urace status` | `src/main.rs` | `--full` flag surfaces cache_hits, savings %, UCR mint count (Sprint 115) |
| G75: No QUICKSTART or operator-first README | `docs/QUICKSTART.md` `README.md` | QUICKSTART 3-step guide; README value-proposition lead (Sprint 116) |
| G76: No cycle latency CI floor | `runtime_loop/mod.rs` | `cycle_latency_under_ceiling` test: 10 cycles avg < 500 ms; Tier 3 CI gate (Sprint 117) |
| G77: Interactive init not default; doctor issues post-init | `Cargo.toml` `src/main.rs` | `interactive-init` moved to default features; init runs doctor inline (Sprint 118) |
| G78: No telemetry tail command | `src/cli.rs` `src/main.rs` | `urace telemetry --tail N` reads `state/telemetry.jsonl` tail-N events as human table (Sprint 119) |
| G79: MVP criteria not formally stated | `PROGRESS.md` `CLAUDE.md` | Cycle 8 complete; all gaps G73–G79 documented closed (Sprint 120) |
| G80: NAT type not wired into P2P startup | `p2p_service.rs` `main.rs` | `check_nat()` called in `start_async()`; NAT type surfaced in `urace doctor` (Sprint 121) |
| G81: No DNS seed bootstrap fallback | `config.rs` | `resolve_bootstrap_peers()` priority chain: env → config → DNS TXT seed (Sprint 122) |
| G82: No bootstrap node runbook | `scripts/bootstrap_node.sh` `docs/BOOTSTRAP_NODE.md` | Setup script + docs; `#[ignore]` smoke test; CI secret gate (Sprint 123) |
| G83: `urace status` shows zero network info | `cli.rs` `main.rs` | `--network` flag surfaces peers, NAT type, DHT size, remote cache (Sprint 124) |
| G84: No peer health monitor | `p2p_service.rs` | `peer_last_seen` DashMap + 30s health task re-pings stale bootstrap peers; doctor warns on 0 peers (Sprint 125) |
| G85: No real-UDP DHT discovery test | `urace-p2p/tests/live_discovery.rs` | `two_node_loopback_discovery` polls routing table up to 2s over real loopback UDP (Sprint 126) |
| G86: Cycle 9 not in CI release gate | `.github/workflows/release-gate.yml` | `network-discovery`, `network-bootstrap-smoke`, `network-status-json`, `cycle-9-gate` jobs added (Sprint 127) |
| G87: `runtime_loop/mod.rs` too large to audit | `runtime_loop/loop_context.rs` | `LoopContext` struct + `new()` extracted; mod.rs 3,603 → 517 lines (Sprint 128) |
| G88: Test block 68% of mod.rs | `runtime_loop/runtime_loop_tests.rs` | 2,443-line test block extracted via `#[path]`; mod.rs 2,958 → 517 lines (Sprint 129) |
| G89: P2P logic mixed into work_dispatch.rs | `runtime_loop/p2p_dispatch.rs` | `try_remote_cache_hit` + `try_p2p_route` extracted; work_dispatch.rs 1,280 → 855 lines (Sprint 130) |
| G90: main.rs mixes dispatch with business logic | `cli_setup.rs` `cli_network.rs` `cli_settlement.rs` `cli_integration.rs` | 5 handler modules created; main.rs 2,037 → 344 lines (Sprint 131) |
| G91: Cycle 10 refactor targets not in CI | `scripts/check_file_sizes.sh` `.github/workflows/release-gate.yml` | `file-size-gate` + `clippy-refactor` + `cycle-10-gate` jobs added (Sprint 132) |
| G92: LightningRail used disposable per-call node | `urace-settlement/src/lightning.rs` | Persistent `adapter: Option<Arc<LightningSettlementAdapter>>` field; `with_adapter()` constructor; `generate_invoice()` and `pay_live()` delegate to adapter (Sprint 133) |
| G93: SettlementManager had no lightning_adapter field | `urace-settlement/src/settlement_manager.rs` | `lightning_adapter` field + `"lightning"` rail arm in `from_config()` + Priority 2.5 in `settle()`; CLI `urace settle lightning pay/generate-invoice` with §62z gate (Sprint 134) |
| G94: No CLI payment confirmation polling | `urace/src/cli_settlement.rs` `urace-settlement/tests/lightning_roundtrip.rs` | `pay` arm polls `check_payment()` every 500ms up to 30s; two-node `#[ignore]` round-trip test (Sprint 135) |
| G95: Real invoice → payment → ledger entry never tested | `urace-settlement/tests/lightning_e2e_env_gated.rs` | Env-gated (`LIGHTNING_TESTNET=1`) test: invoice → pay → poll → `ledger.credit()` → balance assert (Sprint 136) |
| G96: EVM testnet not operator-deployable | `scripts/deploy_evm_testnet.sh` `urace-settlement/tests/evm_testnet_e2e.rs` | Deploy script with network presets; env-gated `#[ignore]` test: sign → submit → receipt poll (Sprints 137–138) |
| G97: §62z + settlement gate not adversarially tested together | `urace/tests/settlement_authority_gate.rs` | Combined test: happy path (financial_operations delegation → AutonomouslyAuthorized) + denial path (no delegation → not authorized) (Sprint 139) |
| G98: Cycle 11 settlement proofs not in CI | `.github/workflows/release-gate.yml` | `settlement-proof` + `cycle-11-gate` jobs added (Sprint 140) |
| G99: Real executor test script ran only one test | `scripts/real_executor_test.sh` | Upgraded to 4-test suite: goal dispatch, quality score, requeue, UCR mint; prerequisite checks; colored summary (Sprint 145) |
| G100: Result cache hit/eviction/TTL never validated in CI | `urace/tests/executor_result_cache.rs` | miss→hit isolation, 50-entry LRU eviction, 1s TTL expiration; `executor-proof` + `cycle-12-gate` CI jobs (Sprints 146–147) |
| G101: No market clearing price oracle | `urace-work/src/work_market.rs` `urace/src/cli_integration.rs` | `market_clearing_price(capability)` median from 300s rolling bid window; `urace work price <cap>` CLI (Sprint 148) |
| G102: Cost savings baseline was always static | `urace-benchmarking/src/cost_savings.rs` | `SavingsSource` enum + `SavingsRecord`; `record_call_with_baseline()` uses live market price when available, blended-multiplier static otherwise (Sprint 149) |
| G103: Feature index had no DHT-backed search | `urace-state/src/feature_index.rs` | `dht_key_for_feature()` sha256 key + `append_with_dht()` stores in KademliaTable; `urace features --query` substring+DHT search (Sprint 150) |
| G104: Peer reputation not visible in status | `urace-ledger/src/ledger_reputation.rs` `urace/src/cli_runtime.rs` | `update_reputation_from_outcome()` + `top_n_peers()`; attestation top-5 section in `urace status --network` (Sprint 151) |
| G105: No operator-defined goal templates | `urace-goals/src/template_store.rs` `urace/src/cli_metrics.rs` | `TemplateStore` append-only JSONL; `urace goals template-add/template-list`; `--template` flag on `urace run` (Sprint 152) |
| G106: No attestation threshold calibration | `urace/src/config.rs` `urace/src/cli_runtime.rs` `urace/src/cli.rs` | `attestation_threshold: u8` on `RuntimeConfig`; doctor warns when live attestor count < threshold; `urace configure attestation-threshold <N>` (Sprint 153) |
| G107: Silent P2P startup — no peer discovery feedback | `urace-p2p/src/p2p_service.rs` `urace/src/cli_runtime.rs` `urace/src/cli.rs` | `peer_count()` on `P2PService`; discovery wait loop prints live counter; `--no-wait` skips it (Sprint 155) |
| G108: TUI has no P2P network visibility | `urace-tui/src/app.rs` `urace-tui/src/ui.rs` `runtime_event.rs` | `NetworkStats` struct; Network panel (peers/DHT/cache hits/gossip); `PeerConnected`/`PeerDropped` events (Sprint 156) |
| G109: Transient settlement errors silently skipped | `urace-settlement/src/lib.rs` `runtime_loop/settlement_trigger.rs` `runtime_event.rs` | `SettlementError::Transient` + `is_transient()`; retry loop (3×, 2s backoff); `SettlementFailed` event; `PEER_DROPPED` telemetry (Sprint 157) |
| G110: urace doctor only checks local config | `urace/src/cli_runtime.rs` | 5 new timeout-bounded checks: DNS seed, peer count, settlement rail, executor health, API key presence (Sprint 158) |
| G111: No MCP or CLI documentation for external integrators | `docs/api/` `urace-mcp/src/tools.rs` | MCP_TOOLS.md, CLI_REFERENCE.md, INTEGRATION_GUIDE.md; rustdoc on is_qualifying_mcp_tool/authority_scope_for_tool (Sprint 159) |
| G112: Closed security gaps had no adversarial tests | `urace/tests/security_audit.rs` | 3 adversarial tests: §62z bypass denied, ledger replay detected, settlement fingerprint mismatch aborts startup (Sprint 160) |
| G113: No concurrent load proof for WorkMarket and CostLedger | `urace/tests/concurrent_cycles.rs` | 100 concurrent tokio tasks; p99 < 2s, RSS growth < 10 MB; latency table printed (Sprint 161) |
| G114: No N-of-M atom fragmentation | `urace-exchange/src/fragment.rs` | `fragment_atom()` Shamir GF(256); `reconstruct_atom_gated()` with `ReassemblyKey` gate (Sprint 164) |
| G115: Fragment DHT storage unimplemented | `urace-exchange/src/fragment_store.rs` | `FragmentStore` with KademliaTable backend; sha256 DHT key per shard (Sprint 165) |
| G116: `acquire()` returns nothing — no proof of equity | `urace-exchange/src/feature_equity.rs` | `acquire()` returns `ReassemblyKey`; HMAC-SHA256 keyed per ledger instance (Sprint 166) |
| G117: Reconstruction not gated on equity | `urace-exchange/src/fragment.rs` | `reconstruct_atom_gated()` requires valid non-zero `ReassemblyKey`; `pub(crate) reconstruct_atom()` for internal use only (Sprint 167) |
| G118: No shard availability proof | `urace-exchange/src/fragment_availability.rs` | SHA-384 per-shard commitments; `prove_availability()` + `verify_availability()` (Sprint 168) |
| G119: No set composition API | `urace-exchange/src/feature_set.rs` | `FeatureSet`; `FeatureCatalog::compose_features()`; sha384 deterministic set ID (Sprint 169) |
| G120: Set pricing allows bundle discount manipulation | `urace-exchange/src/set_equity.rs` | `SetEquityLedger`; anti-manipulation floor: declared < 10% market → 90% market floor (Sprint 170) |
| G121: No set-level atomic borrow | `urace-exchange/src/set_equity.rs` | `borrow_set()` acquires all atoms or rolls back in reverse order; equity cap in `acquire()` (Sprint 171) |
| G122: Fragment/set layer unreachable from operator shell | `urace/src/cli_runtime.rs` | `urace features compose`, `borrow-set`, `fragment-status` subcommands (Sprint 172) |
| G123: Fragment/set security model untested under adversarial conditions | `urace/tests/feature_economy_adversarial.rs` | 4 adversarial tests: fabricated key, below-threshold, partial-failure rollback, availability spoof (Sprint 173) |
| G124: No CI coverage for fragment/set layer | `.github/workflows/release-gate.yml` | `feature-fragment-proof`, `feature-set-composition`, `feature-adversarial`, `cycle-16-gate` jobs (Sprint 174) |
| G125: Feature economy layer undocumented | `docs/FEATURE_ECONOMY.md` `README.md` | Plain-language guide + security property table; README interlink (Sprint 175) |
| G126: No freeform intent input for `urace propose` | `urace/src/cli_work.rs` `urace-goals/src/intent_parser.rs` | `IntentParser::parse()` extracts scope/priority/subtasks; `propose` takes free text (Sprint 176) |
| G127: Task decomposition hints not passed to executor | `urace-executor/src/routing.rs` `urace-goals/src/intent_parser.rs` | `SubtaskSpec` with `version_hint`/`sla_ms` fields on `TaskSpec`; parsed from intent (Sprint 177) |
| G128: Executor outcome hints never become goals | `urace/src/runtime_loop/work_dispatch.rs` `urace-goals/src/outcome_miner.rs` | `OutcomeMiner::mine()` scans output; `AutoGoalEngine::suggest_from_outcomes()` creates goals (Sprint 178) |
| G129: Repeated failures not escalated to debug goals | `urace/src/runtime_loop/loop_context.rs` `urace-goals/src/failure_detector.rs` | `FailurePatternDetector` per-scope consecutive counter; escalates at threshold=3 (Sprint 179) |
| G130: Goal engine has no cross-cycle learning | `urace/src/runtime_loop/cycle.rs` `urace-goals/src/goal_learner.rs` | `GoalLearner` scope weights; `learn_from_store()` + `persist()` each cycle (Sprint 180) |
| G131: Cost savings and quality score not wired to mint | `urace-ledger/src/credit_ledger.rs` `urace-ledger/src/tokenomics.rs` | `adjust_mint_rate(savings_pct)` + `mint_amount_with_quality(delta, score)` (Sprint 181) |
| G132: Feature equity adoption disconnected from goal priority; single-node market price degrades silently | `urace-exchange/src/set_equity.rs` `urace-goals/src/auto_goals.rs` `urace-work/src/work_market.rs` | `FeatureBorrowed` event boosts goal priority; geometric mean fallback for <3 bids (Sprint 182) |
| G133: Cycle 17 not in CI release gate | `.github/workflows/release-gate.yml` | `intent-proof`, `self-improvement-proof`, `economic-feedback-proof`, `cycle-17-gate` jobs added (Sprint 183) |
| G134: RuntimeHandle not wired into Axum state; web UI reads stale files | `urace-web/src/lib.rs` `urace-web/src/routes/vitals.rs` `urace-web/src/routes/events.rs` | `AppState::runtime_handle`; `/api/vitals` queries live store; `/api/events` SSE stream (Sprint 187) |
| G135: TUI has no live event bridge from RuntimeHandle | `urace-tui/src/app.rs` | `TuiEvent` enum; `App::handle_runtime_event()`; work queue bounded at 100 (Sprint 186) |
| G136: WorkList/WorkBid unreachable from CLI without live daemon | `urace-mcp/src/server.rs` `urace/src/cli_integration.rs` | Early-dispatch bypasses goal_store check; `handle_work_with_handle()` (Sprint 185) |
| G137: web UI reads state files rather than querying the live daemon | `urace-web/src/routes/vitals.rs` | `live_goal_count` from `VitalsQuery` via RuntimeHandle; `live: true` flag (Sprint 187) |
| G138: §62z failures undocumented in CLI help; Python fallback ambiguity | `urace/src/cli.rs` `urace/src/lib.rs` `urace/tests/cli_help_authority.rs` | `long_about` on `Propose`/`Settle`/`Run`/`Github` variants; `cli_help_shows_authority_scope` test (Sprint 188) |
| G139: Cycle 18 not in CI release gate; UX wiring proofs unenforced | `.github/workflows/release-gate.yml` | `ux-daemon-mutations`, `ux-live-events`, `ux-cli-help`, `cycle-18-gate` jobs added (Sprint 189) |
| G140: Lightning testnet credentials never validated; `connect_testnet()` and `health_check()` absent | `urace-settlement/src/lightning.rs` `urace-settlement/src/settlement_manager.rs` | `connect_testnet()` + `ping()` on `LightningSettlementAdapter`; `SettlementHealth` + `health_check()` on `SettlementManager` (Sprint 190) |
| G141: Lightning invoice → pay → ledger credit chain never proven on testnet | `urace-settlement/tests/lightning_e2e_full.rs` `urace-ledger/src/lib.rs` | `SettlementSource` enum; `lightning_e2e_invoice_pay_ledger_env_gated` #[ignore] test; poll timeout 60s (Sprint 191) |
| G142: EVM deployment limited to hardhat local; no public testnet path | `scripts/deploy_evm_testnet.sh` `urace-settlement/src/evm.rs` `urace-settlement/tests/evm_deploy.rs` | `--network` flag (local/mumbai/sepolia); `deploy_contract()` on `EvmSettlementAdapter`; `evm_testnet_deploy_env_gated` #[ignore] test (Sprint 192) |
| G143: EVM receipt polling has no retry; no gas price estimation; InsufficientFunds opaque | `urace-settlement/src/evm.rs` `urace-settlement/src/lib.rs` `urace-settlement/tests/evm_production.rs` | `poll_receipt_with_retry()`; `estimate_gas_price()` with 10% buffer; `check_sufficient_funds()`; `ReceiptTimeout`/`InsufficientFunds` error variants (Sprint 193) |
| G144: No operator UI for settlement rail selection; manual TOML edit required | `urace/src/cli_settlement.rs` `urace/src/config.rs` `urace-web/src/routes/config.rs` `config.html` | `urace settle configure --rail`; `configure_settlement_rail_to_file()`; web `/api/config/settlement` POST; Settlement section in config template (Sprint 194) |
| G145: Settlement trust surface had no combined adversarial proof | `urace-settlement/src/settlement_manager.rs` `urace/tests/settlement_combined_proof.rs` | `try_settle()` with `Arc<AtomicBool>` lock → `AlreadySettling`; 5-test file: §62z happy/denial, fingerprint abort, concurrent winner (Sprint 195) |
| G146: Cycle 19 not in CI release gate; EVM/Lightning proofs unenforced on push | `.github/workflows/release-gate.yml` | `lightning-proof`, `evm-proof` (env-gated advisory); `settlement-adversarial`, `cycle-19-gate` (always runs) jobs added (Sprint 196) |
| G147: No production bootstrap node or DNS TXT record | `urace/src/cli_network.rs` `urace/src/cli.rs` `scripts/deploy_bootstrap_node.sh` | `urace network bootstrap-node start/status/addr`; stable peer_id in `state/bootstrap_node.peer_id`; DNS TXT `_urace-peers.urace.dev IN TXT "peer_id@host:port"`; deploy script + `docs/BOOTSTRAP_NODE_DEPLOY.md` (Sprint 197) |
| G148: DNS seed path exists but no test with a real live TXT record | `urace/src/config.rs` `urace/tests/dns_seed_live.rs` | `pub fn resolve_bootstrap_peers_from_dns()`; `#[ignore]` test `dns_seed_resolves_to_live_bootstrap_peer`; `dns-seed-live` advisory CI job gated on `URACE_DNS_SEED` secret (Sprint 198) |
| G149: Cross-node borrow never proven between separate machines | `urace/tests/external_borrow.rs` `scripts/two_node_external_borrow.sh` | `#[ignore]` test `two_node_external_borrow_transfers_ucr`; polls `peer_count>=1` then `remote_asset_cache.len()>=1`; human-runnable script; `external-borrow-proof` advisory CI job; `docs/NETWORK_GENESIS.md` (Sprint 199) |
| G150: Cycle 20 proofs not in CI release gate; network-genesis unit tests unenforced on push | `.github/workflows/release-gate.yml` | `network-genesis-bootstrap` always-runs job (`cargo test -p urace --test bootstrap_node`); `cycle-20-gate` hard gate depending on unit, tier1, tier2, tier3, network-genesis-bootstrap (Sprint 200) |
| G151: `IntentParser` is heuristic-only; ambiguous NL fails silently | `urace-goals/src/claude_intent_parser.rs` `urace-goals/src/intent_parser.rs` | `ClaudeIntentParser::parse()` async; calls `claude-haiku-4-5-20251001` via Anthropic API; `confidence: f32` on `ParsedIntent`; falls back to heuristic when `ANTHROPIC_API_KEY` absent; `#[ignore]` test `claude_intent_parser_extracts_ambiguous_text` (Sprint 201) |
| G152: no confidence score or correction path for intent extraction | `urace-goals/src/claude_intent_parser.rs` `urace-goals/src/intent_parser.rs` | `clarification_question: Option<String>` on `ParsedIntent`; `CONFIDENCE_THRESHOLD = 0.7`; Claude sets `clarification_question` when confidence < threshold; heuristic always returns None; test `intent_requires_clarification_below_threshold` (Sprint 202) |
| G153: no operator confirmation before goal creation | `urace/src/cli_work.rs` `urace/tests/propose_dry_run.rs` | `--dry-run` flag on `ProposeArgs`; `handle_propose` short-circuits before authority gate; prints extracted intent + clarification question; test `propose_dry_run_shows_extracted_intent` (Sprint 203) |
| G154: Cycle 21 not in CI release gate | `.github/workflows/release-gate.yml` | `intent-llm-proof` (advisory); `intent-clarification-proof` + `propose-dry-run-proof` (always-runs); `cycle-21-gate` hard gate (Sprint 204) |
| G155: no on-chain UCR ERC20 contract deployed | `urace-settlement/src/evm.rs` `urace-settlement/tests/evm_ucr_sepolia.rs` | `POLYGON_AMOY_CHAIN_ID`, `POLYGON_AMOY_RPC`, `UCR_TOKEN_NAME` constants; `ucr_erc20_contract_deploy` always-runs test; `evm_ucr_sepolia_live_deploy` `#[ignore]` test (Sprint 205) |
| G156: no ledger-to-chain bridge; `urace withdraw` does not exist | `urace/src/cli.rs` `urace/src/cli_settlement.rs` `urace/tests/withdraw.rs` | `Withdraw(WithdrawArgs)` command; `handle_withdraw` §62z-gated (financial_operations); `submit_transfer` via `EvmSettlementAdapter`; two tests: denied without delegation, authorized with default config (Sprint 206) |
| G157: on-chain Transfer events not monitored; no reputation boost | `urace-settlement/src/evm.rs` `urace-ledger/src/ledger_reputation.rs` `urace/tests/onchain_transfer.rs` | `TransferEvent` struct; `poll_transfer_events()` via `eth_getLogs`; `update_reputation_from_onchain_transfer()` on `ReputationStore`; 3 tests (Sprint 207) |
| G158: `urace token` subcommand absent | `urace/src/cli.rs` `urace/src/cli_settlement.rs` | `Token { cmd: TokenCommands }` with Balance/History/Withdraw/Stake; `handle_token()` dispatcher (Sprint 208) |
| G159: Cycle 22 not in CI release gate | `.github/workflows/release-gate.yml` | `ucr-erc20-deploy-proof`, `withdraw-proof`, `onchain-transfer-proof` (always-runs); `cycle-22-gate` hard gate (Sprint 209) |
| G160: real OpenHands never runs in CI; human-only via `real_executor_test.sh` | `.github/workflows/release-gate.yml` | `openhands-real-proof` advisory job; runs `openhands_real_integration_goal_dispatch --ignored` when `OPENHANDS_URL` + `ANTHROPIC_API_KEY` secrets are set (Sprint 210) |
| G161: no Prometheus metrics; no scrape endpoint | `urace-web/src/routes/prom.rs` | `GET /metrics` Prometheus text exposition format; exposes ucr_balance/cycle_count/cache_hits/peer_count (Sprint 211) |
| G162: single bootstrap node; no redundancy | `docs/BOOTSTRAP_MESH.md` | 3-region mesh runbook; DNS TXT records for all three; `deploy_bootstrap_node.sh` per region (Sprint 212) |
| G163: operators must build from source; Rust toolchain required | `core/Cargo.toml` `core/crates/urace/Cargo.toml` | `[workspace.metadata.dist]` cargo-dist config; 4 target triples; `[package.metadata.dist] dist = true` on urace binary (Sprint 213) |
| G164: Cycle 23 not in CI release gate | `.github/workflows/release-gate.yml` | `prometheus-metrics-proof`, `binary-release-proof` (always-runs); `cycle-23-gate` hard gate (Sprint 214) |
| G165: no live capability marketplace; `urace market` unreachable without live daemon | `urace/src/cli_work.rs` `urace/src/cli.rs` | `urace market browse [capability]` reads `state/asset_registry.jsonl`, deduplicates by (peer_id, capability_tag), prints table; `urace market price <cap>` queries `WorkMarket::market_clearing_price()` (Sprint 219) |
| G166: reputation staking is design-only; `urace token stake` absent | `urace/src/cli_settlement.rs` | `stake_collateral()` persists to `state/staked_collateral.json`; `read_staked_collateral()` reads total; `SybilGate::check_and_record_collateral()` gates admission on staked amount (Sprint 220) |
| G167: no mainnet Lightning path; testnet only | `urace-settlement/src/managed_lightning.rs` | `LightningNetwork` enum (`Testnet`/`Mainnet`); `network` field on `ManagedLightningClient`; `connect_mainnet()` validates key against Strike mainnet balance endpoint (Sprint 221) |
| G168: Cycle 24 not in CI release gate | `.github/workflows/release-gate.yml` | `market-browse-proof`, `stake-proof`, `mainnet-lightning-proof` (always-runs); `cycle-24-gate` hard gate (Sprint 222) |
| G169: Executor output has no layer boundary enforcement | `urace-executor/src/layer_diff.rs` | `LayerDiffEnforcer` with `allowed_prefixes`; `enforce()` partitions changes; `touches_protected_layer()` guards docs/, .github/, state/, scripts/ (Sprint 246) |
| G170: Executor work starts from arbitrary git state; no isolation check | `urace-executor/src/baseline_isolation.rs` | `BaselineBranchIsolator`; `check()` detects DirtyWorkingTree/BaselineMismatch/Clean; `is_isolated()` gate (Sprint 247) |
| G171: No fallback when OpenHands unavailable; tasks silently dropped | `urace-executor/src/native_fallback.rs` | `NativeFallbackExecutor::execute()` runs `sh -c` with stdout/stderr capture; `should_fallback()` gates on OPENHANDS_URL (Sprint 248) |
| G172: No ExecutorClass enum or per-class safety profiles | `urace-executor/src/executor_class.rs` | `ExecutorClass` enum (AIAgent/LLMApi/NativeProcess/McpServer/P2PPeer/ExternalApi); `TrustLevel`; per-class `RetryPolicy` reference; `ExecutorRegistry` (Sprint 283) |
| G173: NativeProcess shell injection — `sh -c` with unsanitized command string | `urace-executor/src/native_fallback.rs` | `NativeTask.argv: Vec<String>`; `Command::new(argv[0]).args(argv[1..])` replaces `sh -c`; metachar strip on deprecated `command: String` path (Sprint 284) |
| G174: No per-class output validation — NativeProcess and LLMApi bypass JSON validator | `urace-executor/src/output_validator.rs` | `validate_for_class(raw, class, schema)` routes: NativeProcess→plaintext 512KB, LLMApi→text 256KB, AIAgent→JSON 1MB, ExternalApi→JSON 256KB (Sprint 285) |
| G175: No executor input schema validation at dispatch boundary | `urace-executor/src/input_validator.rs` | `validate_task_spec(spec, class)` required fields, size limits; `NativeProcess` metachar strip with `InputSanitized` telemetry warning (Sprint 286) |
| G176: Cycle 41 not in CI release gate | `.github/workflows/release-gate.yml` | `executor-taxonomy` job + `cycle-41-gate` hard gate (Sprint 287) |
| G177: `CostRecord` has no `cost_type`, `executor_class`, or `goal_id` | `urace-cost/src/cost_type.rs` `urace-cost/src/cost_tracker.rs` | `CostType` enum (Inference/Execution/Settlement/P2PRouting/Overhead); provenance fields on `CostRecord` (Sprint 288) |
| G178: `SavingsRecord` has no `goal_id` or `executor_class` | `urace-benchmarking/src/cost_savings.rs` | `goal_id`, `executor_class`, `trigger_id` added to `SavingsRecord` (Sprint 289) |
| G179: `CreditEntry` has no structured `cost_type` or `trigger_chain_id` | `urace-ledger/src/credit_ledger.rs` | `cost_type: CostType` + `trigger_chain_id` in JSONL payload; `JournalEventKind::CostComparison` gains `goal_id`/`executor_class`/`cost_type` (Sprint 289) |
| G180: `Goal` has no `TriggerChain` or `market_signal_id` | `urace-goals/src/goal.rs` | `trigger_chain: Vec<String>` + `market_signal_id: Option<String>`; populated by auto_goals, outcome_miner, failure_detector (Sprint 290) |
| G181: Provenance not threaded through settlement and reputation | `urace-settlement/src/settlement_manager.rs` `urace-ledger/src/ledger_reputation.rs` | `SettlementRecord.goal_id`; `update_reputation_from_outcome()` takes `goal_id` (Sprint 291) |
| G182: No `urace goals trace` command | `urace/src/cli_work.rs` `urace-cost/src/cost_tracker.rs` | `urace goals trace <goal_id>` walks TriggerChain, queries costs_for_goal, prints provenance table (Sprint 292) |
| G183: No KPI ROI queries from provenance data | `urace/src/cli_metrics.rs` | `urace kpi roi`, `urace kpi savings-by-class`, `urace kpi goal-completion-rate` using goal_id provenance links (Sprint 293) |
| G184: Cycle 42 not in CI release gate | `.github/workflows/release-gate.yml` | `cost-provenance-proof`, `goal-provenance-proof`, `kpi-queries-proof` jobs + `cycle-42-gate` (Sprint 294) |
| G185: OpenHands adapter has no request timeout; hung tasks hold dispatch slots | `urace-executor/src/openhands_adapter.rs` | `reqwest` client built with `.timeout(config.request_timeout_secs)`; `ExecutorConfig.request_timeout_secs` (default 120) (Sprint 295) |
| G186: Token budget not checked proactively before dispatch; reactive 429 only | `urace-cost/src/token_budget.rs` `urace/src/runtime_loop/work_dispatch.rs` | `TokenBudgetTracker` JSONL-backed; `remaining_budget()` checked before AIAgent/LLMApi dispatch; doctor reports usage (Sprint 296) |
| G187: ExecutorUnavailable events not emitted per class | `urace/src/runtime_event.rs` `urace-tui/src/app.rs` | `RuntimeEvent::ExecutorUnavailable { class, reason, retry_in_secs }`; TUI per-class status indicator; telemetry append (Sprint 297) |
| G188: Circuit breaker threshold and retry stages hardcoded, not in config | `urace/src/config.rs` `urace/src/circuit_breaker.rs` `urace-executor/src/retry_engine.rs` | `ResilienceConfig` block; `CircuitBreaker::new_with_config()`; `RetryPolicy::for_class_with_config()` (Sprint 298) |
| G189: Cycle 43 not in CI release gate | `.github/workflows/release-gate.yml` | `executor-hardening-proof`, `token-budget-proof`, `resilience-config-proof` jobs + `cycle-43-gate` (Sprint 299) |
| G190: `AutoTuneConfig` block absent; no per-axis toggles for adaptive parameters | `urace/src/config.rs` `urace/src/cli.rs` | `AutoTuneConfig` struct (quality_threshold, stuck_goal_timeout, max_concurrent_tasks, mint_rate, model_selection, market_priority_boost booleans); `urace configure auto-tune` (Sprint 300) |
| G191: `quality_threshold` is static; not adaptive to observed score distribution | `urace-goals/src/goal_learner.rs` `urace/src/runtime_loop/cycle.rs` | `observe_quality_score()`; `auto_adjusted_quality_threshold()` returns p25 of last-50 window clamped [0.4, 0.9] (Sprint 301) |
| G192: `stuck_goal_timeout` and `max_concurrent_tasks` are static defaults | `urace-goals/src/goal_learner.rs` `urace/src/runtime_loop/loop_context.rs` | `observe_completion_time_ms()`; timeout → p90×1.5; concurrency → backlog/latency adaptive (Sprint 302) |
| G193: WorkMarket market price not wired into goal priority | `urace-work/src/work_market.rs` `urace-goals/src/goal.rs` `urace/src/runtime_loop/cycle.rs` | `market_priority_signal()` → [0,30] boost; `apply_market_signal()` on Goal; per-cycle application (Sprint 303) |
| G194: AutoTuner decay and prior_weight hardcoded, not configurable | `urace-cost/src/auto_tuner.rs` `urace/src/runtime_loop/loop_context.rs` | `AutoTuner::new_with_config(decay, prior_weight)` from `AutoTuneConfig`; decay clamped [0.90, 0.9999] (Sprint 304) |
| G195: Hardcoded constants not in config: output max_bytes, bid rate, intent confidence threshold, forbidden patterns | `urace-executor/src/output_validator.rs` `urace-work/src/work_market.rs` `urace-goals/src/claude_intent_parser.rs` | `ExecutorConfig.max_output_bytes`, `extra_forbidden_patterns`, `intent_confidence_threshold`; `NetworkConfig.max_bids_per_peer_per_window`, `bid_rate_window_secs` (Sprint 305) |
| G196: Cycle 44 not in CI release gate | `.github/workflows/release-gate.yml` | `auto-tune-proof`, `market-intelligence-proof`, `config-completeness-proof` jobs + `cycle-44-gate` (Sprint 306) |
| G197: Intent parser falls directly to heuristic on API failure; no fallback LLM endpoint | `urace-goals/src/claude_intent_parser.rs` | `fallback_llm_endpoint` in `ExecutorConfig`; parse chain: Anthropic API → OpenAI-compatible fallback → heuristic; each step 10s timeout (Sprint 307) |
| G198: `ExecutorClass::LLMApi` has no live adapter registered | `urace-adapters/src/llm_api.rs` | `LlmApiAdapter` OpenAI-compatible `/v1/chat/completions`; used for clarification escalation, capability tag matching, outcome summarization (Sprint 308) |
| G199: Semantic injection not detected in string field values of executor outputs | `urace-executor/src/output_validator.rs` | `scan_string_values()` walks JSON tree; `ValidationWarning::PossibleInjection` non-fatal; gated by `ExecutorConfig.semantic_injection_check` (Sprint 309) |
| G200: Goal-derived executor inputs not sanitized per class before dispatch | `urace-executor/src/input_sanitizer.rs` | `sanitize_for_class(spec, class)` per-class field sanitization; NativeProcess metachar strip, AIAgent 8KB truncation, LLMApi null-byte strip, P2PPeer UUID validation (Sprint 310) |
| G201: Cycle 45 not in CI release gate | `.github/workflows/release-gate.yml` | `intent-resilience-proof`, `llm-api-adapter-proof`, `io-safety-proof` jobs + `cycle-45-gate` (Sprint 311) |
| G202: `urace-config` shared crate absent — `ResilienceConfig`/`AutoTuneConfig`/`ExecutorParams`/`NetworkParams` inaccessible to `urace-executor`, `urace-goals`, `urace-work` | `core/crates/urace-config/` | new leaf crate; re-exported by `urace`; added to downstream deps (Sprint 312) |
| G203: `SettlementJournalReader` absent — `urace goals trace` cannot query settlements by `goal_id` | `urace-settlement/src/journal_reader.rs` | `SettlementJournalReader::settlements_for_goal()` scans `state/settlement_records.jsonl` (Sprint 292 patched, Sprint 312 unblocks) |
| G204: No journal-driven replayability — cannot reconstruct system state from epoch range | `urace-ledger/src/replay.rs` | `JournalReplayer::replay_range(from, to)`; `urace replay --from --to` timeline command (Sprint 313) |
| G205: No audit log export — `urace goals trace` is single-goal debug, not compliance audit | `urace-ledger/src/audit_exporter.rs` | `AuditExporter::export(from, to, format)`; `urace audit export` with JSON/CSV/text output (Sprint 314) |
| G206: OTel spans not enriched with provenance fields (`goal_id`, `CostType`, `TriggerChain`, `executor_class`) | `urace-adapters/src/otel.rs` | span attributes: `urace.goal_id`, `urace.cost_type`, `urace.executor_class`, `urace.trigger_chain_depth`, `urace.authority_grant_id` (Sprint 315) |
| G207: `TriggerChain` not bridged to in-toto supply chain link sequence | `urace-adapters/src/intoto.rs` | `generate_link_record()` accepts `trigger_chain`; each element is a material entry; Sigstore attestation gains `urace.trigger_chain_root` claim (Sprint 316) |
| G208: LangGraph/Mesh-LLM/Olas adapters not registered in `ExecutorRegistry` (feature-gated gap) | `urace/src/runtime_loop/loop_context.rs` | `#[cfg(feature = "...")]` conditional registration; LangGraph→AIAgent, Mesh-LLM→LLMApi, Olas→P2PPeer (Sprint 317) |
| G209: Auto-tune has no anti-thrashing mechanism — no dampening, hysteresis, or configurable `min_observations` | `urace-config` crate `AutoTuneConfig` `urace-goals/src/goal_learner.rs` | `min_observations`, `adjustment_interval_cycles`, `change_threshold_pct` in `AutoTuneConfig`; `should_adjust()` gate in `GoalLearner` (Sprint 318) |
| G210: No P2P market KPI command — bid volume, clearing price trends, peer reputation distribution absent | `urace-work/src/work_market.rs` `urace-ledger/src/ledger_reputation.rs` | `urace kpi market [--capability] [--window]`; `bid_volume_last_n_secs`, `clearing_price_history`, `peer_count_by_reputation_tier`, `borrow_supply_ratio` (Sprint 319) |
| G211: JSONL schema versioning absent — no migration path, no doctor warning on version mismatch | `urace-ledger/src/schema_version.rs` | `SchemaVersionStore`; `urace migrate [--dry-run]`; doctor warns on stale schema (Sprint 320) |
| G212: New `RuntimeConfig` blocks lack explicit `#[serde(default)]` audit — startup fails on old configs | `urace-config` crate all structs | all fields have named `#[serde(default = "fn")]`; CI test `all_config_fields_have_serde_defaults` (Sprint 320) |
| G213: No agnostic `Executor` trait — concrete adapters not interchangeable per class | `urace-executor/src/executor_trait.rs` | `Executor` trait with `execute(&TaskSpec) -> ExecutorResult`; `ExecutorOutput` enum; dispatch holds `Arc<dyn Executor>` (Sprint 322) |
| G214: `ClaudeAgentAdapter` absent — Claude agentic mode (tool_use, extended thinking) not available as AIAgent class | `urace-executor/src/claude_agent_adapter.rs` | Anthropic Messages API agentic mode; `claude_agent` Cargo feature (default on); best for planning/reasoning/review/docs/architecture (Sprint 323) |
| G215: `CodexAdapter` absent — Codex/GPT-4o not available as AIAgent class | `urace-executor/src/codex_adapter.rs` | OpenAI-compatible `/v1/chat/completions`; `codex` Cargo feature (default off); best for code_generation/completion/quick_fix (Sprint 324) |
| G216: No `AgentCapabilityProfile` — routing blind to agent strengths; AutoTuner lacks static priors per agent | `urace-executor/src/capability_profile.rs` | `CapabilityDimension` enum; static profiles for OpenHands/Claude/Codex/LangGraph/Mesh-LLM; AutoTuner uses `(agent_id, dimension)` as observation key (Sprint 325) |
| G217: `HybridAIAgentRouter` absent — no capability-aware multi-agent routing with subtask-level dispatch | `urace-executor/src/hybrid_router.rs` | scores agents by `CapabilityDimension` match + AutoTuner; routes whole tasks or individual `SubtaskSpec` entries; failed agent re-routes to next best (Sprint 326) |
| G218: No per-scope executor class pinning — operators cannot bind a scope to a specific agent | `urace-config` crate `ScopeExecutorPin` `urace/src/cli.rs` | `scope_executor_pins` in `RuntimeConfig`; `urace configure executor-pin add/list/remove`; glob pattern matching (Sprint 327) |
| G219: LLMApi class has no agnostic multi-backend adapter — Mesh-LLM/OpenAI-compat not unified | `urace-adapters/src/llm_api_router.rs` | `LlmApiRouter` priority chain: Anthropic → OpenAI-compat → Mesh-LLM (feature-gated); `ClaudeIntentParser` refactored to use router (Sprint 328) |
| G220: Cycle 46 not in CI release gate | `.github/workflows/release-gate.yml` | 9 proof jobs + `cycle-46-gate` hard gate (Sprint 321) |
| G221: Cycle 47 not in CI release gate | `.github/workflows/release-gate.yml` | 7 proof jobs + `cycle-47-gate` hard gate (Sprint 329) |

---

## Release gates (Sprints 71, 90, 100, 102, 109, 113, 114, 117, 119, 120, 127, 132, 140, 147, 153, 174, 183, 189, 196, 200, 204, 222, 248, 287, 294, 299, 306, 311, 321, 329)

A green `.github/workflows/release-gate.yml` run is the URACE OSS release criterion.

| Tier | Command | Timeout |
|------|---------|---------|
| Unit | `cargo test --workspace` | 15 min |
| Tier 1 | `cargo test -p urace -- goal_lifecycle` | 5 min |
| Tier 1 | `cargo test -p urace -- tier1_e2e_smoke` | 5 min |
| Tier 1 | `cargo test -p urace -- full_value_chain_smoke` | 5 min |
| Tier 2 | `cargo test -p urace-p2p --features p2p_integration_test -- --test-threads=1` | 5 min |
| Tier 2 | `cargo test -p urace --features full_p2p_test -- two_node_gossip_borrow_cycle` | 5 min |
| Tier 3 | `cargo test -p urace -- safe_mode_100_cycle_simulation` | 5 min |
| Tier 3 | `cargo test -p urace --test stability_1000_cycles` | 15 min |
| Tier 3 | `cargo test -p urace -- cycle_latency_under_ceiling` | 5 min |
| Tier 4 | `bash scripts/onboarding_test.sh` | 10 min |
| Cycle 16 | `cargo test -p urace-exchange -- fragment set_equity set_borrow_flow` | 5 min |
| Cycle 16 | `cargo test -p urace --test feature_economy_adversarial` | 5 min |
| Cycle 17 | `cargo test -p urace --test propose_intent` | 5 min |
| Cycle 17 | `cargo test -p urace --test outcome_synthesis && cargo test -p urace --test failure_mining && cargo test -p urace --test goal_learning` | 5 min |
| Cycle 17 | `cargo test -p urace --test economic_feedback && cargo test -p urace --test equity_goal_priority && cargo test -p urace-work -- single_node_market_price_fallback` | 5 min |
| Cycle 18 | `cargo test -p urace --test cli_daemon_mutations && cargo test -p urace --test work_market_cli -- work_list_returns_live_queue` | 5 min |
| Cycle 18 | `cargo test -p urace --test tui_live_events && cargo test -p urace --test web_live` | 5 min |
| Cycle 18 | `cargo test -p urace --test cli_help_authority` | 5 min |
| Cycle 19 | `cargo test -p urace-settlement --test evm_production && cargo test -p urace --test settle_configure && cargo test -p urace --test settlement_combined_proof` | 5 min |
| Cycle 20 | `cargo test -p urace --test bootstrap_node` | 5 min |
| Cycle 21 | `cargo test -p urace-goals -- intent_requires_clarification_below_threshold && cargo test -p urace --test propose_dry_run` | 5 min |
| Cycle 24 | `cargo test -p urace --lib -- market_browse` | 5 min |
| Cycle 24 | `cargo test -p urace --lib -- stake` | 5 min |
| Cycle 24 | `cargo test -p urace-settlement -- mainnet_lightning_health_check_returns_ready lightning_network` | 5 min |
| Cycle 32 | `cargo test -p urace-executor -- layer_diff baseline_isolation native_fallback && cargo test -p urace --test openhands_hardening` | 5 min |
| Cycle 41 | `cargo test -p urace-executor -- executor_class trust_level injection_fix per_class_validation input_schema` | 5 min |
| Cycle 42 | `cargo test -p urace-cost -- cost_type provenance && cargo test -p urace-goals -- trigger_chain market_signal && cargo test -p urace -- goals_trace kpi_roi savings_by_class` | 5 min |
| Cycle 43 | `cargo test -p urace-executor -- timeout && cargo test -p urace-cost -- token_budget && cargo test -p urace -- executor_unavailable_event circuit_breaker_config retry_config` | 5 min |
| Cycle 44 | `cargo test -p urace-work -- market_signal && cargo test -p urace -- auto_tune_config adaptive_quality adaptive_timeout market_priority && cargo test -p urace-executor -- output_validator_config` | 5 min |
| Cycle 45 | `cargo test -p urace-goals -- fallback_llm intent_heuristic_last_resort && cargo test -p urace-adapters -- llm_api && cargo test -p urace-executor -- semantic_injection input_sanitizer` | 5 min |
| Cycle 46 | `cargo test -p urace-config -- all_config_fields_have_serde_defaults && cargo build -p urace-executor -p urace-goals -p urace-work && cargo test -p urace-ledger -- replay_range migrate_adds_missing_fields && cargo test -p urace-adapters -- dispatch_span_carries_goal_id link_record_includes_trigger_chain && cargo test -p urace-work -- bid_volume clearing_price_history` | 10 min |
| Cycle 47 | `cargo test -p urace-executor -- executor_trait profile_registry hybrid_router_selects_correctly subtask_routes_independently && cargo test -p urace -- executor_pin_overrides_router && cargo test -p urace-adapters -- llm_router_uses_first_available` | 5 min |
| Docs | `cargo doc --no-deps` (zero warnings) | — |
| Package | `cargo package --list --allow-dirty -p urace` | — |
