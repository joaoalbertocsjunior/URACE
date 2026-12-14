# URACE — Definition of Done Chain

Pre-CI-refactor snapshot generated 2026-12-13.
Each row: gap ID → proof artifact → CI job → closing commit.

---

## How to read this table

| Column | Meaning |
|--------|---------|
| Gap | CLAUDE.md gap ID (Gxxx) or arc name for older cycles |
| Proof | Test name, CLI command, or document |
| CI Job | Workflow job in release-gate.yml |
| Commit | Closing commit hash |
| Status | ✅ Closed, 🔲 Open |

For cycles 1–24 the arc name is used as the DoD entry because CLAUDE.md gap IDs were not yet defined for those sprints. For cycles 41–47 each individual gap is listed.

---

## Foundation — Sprints 1–41

**Arc:** Governance kernel, execution loop, economics, P2P, operator CLI  
**Closing commit:** [70728b1](https://github.com/joaoalbertocambauva/URACE/commit/70728b1)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| §62z authority boundary | `cargo test --workspace` | unit | 70728b1 | ✅ |
| HMAC-chained append-only ledger | `cargo test --workspace` | unit | 70728b1 | ✅ |
| OpenHands execution integration | `cargo test --workspace` | unit | 70728b1 | ✅ |
| UCR mint on qualified acceptance | `cargo test --workspace` | unit | 70728b1 | ✅ |
| Kademlia DHT + sybil collateral | `cargo test --workspace` | unit | 70728b1 | ✅ |

---

## Cycle 1 — Loop Decomposition (Sprints 42–50)

**Arc:** Economic correctness, P2P integration, operational completeness  
**Closing commit:** [77896dc](https://github.com/joaoalbertocambauva/URACE/commit/77896dc)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| Loop decomposition | `goal_lifecycle` test | tier1 | 77896dc | ✅ |
| Cross-peer UCR settlement | `two_node_gossip_borrow_cycle` | tier2 | 77896dc | ✅ |
| MCP runtime bridge | `cargo test --workspace` | unit | 77896dc | ✅ |
| TUI live events | `cargo test --workspace` | unit | 77896dc | ✅ |

---

## Cycle 2 — Foundation Proof (Sprints 51–56)

**Arc:** Each gap closed with a falsifiable test or CLI command  
**Closing commit:** [eba7d7c](https://github.com/joaoalbertocambauva/URACE/commit/eba7d7c)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G10: Authority gate adversarial hardening | `phrase_blocked_with_base64_encoding` | unit | eba7d7c | ✅ |
| G11: MCP bridge write path | `mcp_execute_task` live executor | unit | eba7d7c | ✅ |
| G12: RuntimeEvent expansion | `TaskDispatched`, `TaskCompleted` variants | unit | eba7d7c | ✅ |
| G13: Default settlement path | `NoneConfirmed` rail accumulates | unit | eba7d7c | ✅ |
| G14: Empirical cost savings | `real_p2p_savings` benchmark ≥30% | unit | eba7d7c | ✅ |
| G15: Executor first-run path | `NativeBootstrapExecutor` doctor check | unit | eba7d7c | ✅ |

---

## Cycle 3 — Tier 1: Single-Node Loop (Sprints 57–71)

**Arc:** Real goal end-to-end: plan → execute → quality → mint  
**Closing commit:** [d5b559e](https://github.com/joaoalbertocambauva/URACE/commit/d5b559e)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G16–G30: Single-node loop gaps | `tier1_e2e_smoke` | Tier 1 — Full E2E smoke | d5b559e | ✅ |
| Tier 1 gate | `cargo test -p urace --lib -- tier1_e2e_smoke` | Tier 1 — Full E2E smoke (stub mode) | d5b559e | ✅ |

---

## Cycle 4 — Tier 2: P2P Buy/Sell (Sprints 72–91)

**Arc:** Two nodes, borrow, transfer, settlement  
**Closing commit:** [b4a607d](https://github.com/joaoalbertocambauva/URACE/commit/b4a607d)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G31–G50: P2P two-node gaps | `tier2_two_node_full_borrow_cycle` | Tier 2 — P2P integration tests | b4a607d | ✅ |
| Tier 2 gate | `cargo test -p urace-p2p --features p2p_integration_test` | Tier 2 — P2P integration tests | b4a607d | ✅ |

---

## Cycle 5 — Tier 3: Autonomous Safe Mode (Sprints 92–101)

**Arc:** Unsupervised 24h run, feature index, best-default config  
**Closing commit:** [301553c](https://github.com/joaoalbertocambauva/URACE/commit/301553c)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G51–G60: Safe-mode + feature index gaps | `safe_mode_100_cycle_simulation` | Tier 3 — 24h safe-run simulation | 301553c | ✅ |
| Tier 3 gate | `cargo test -p urace --test tier3_safe_run_smoke` | Tier 3 — 24h safe-run simulation | 301553c | ✅ |

---

## Cycle 6 — Tier 4: OSS Release Readiness (Sprints 102–106)

**Arc:** 10-minute onboarding, public API, CHANGELOG, CI gate  
**Closing commit:** [24beb6e](https://github.com/joaoalbertocambauva/URACE/commit/24beb6e)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G61–G65: OSS readiness gaps | `bash scripts/onboarding_test.sh` | Tier 4 — Onboarding script | 24beb6e | ✅ |
| Package readiness | `cargo package --list --allow-dirty -p urace` | Package readiness | 24beb6e | ✅ |

---

## Cycle 7 — Proof Gaps (Sprints 107–113)

**Arc:** Gossip dispatch, full value chain, settlement proof, demo  
**Closing commit:** [0dc1bfa](https://github.com/joaoalbertocambauva/URACE/commit/0dc1bfa)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G66: Gossip cache unreachable | `full_value_chain_smoke` | Tier 1 — Full value chain smoke | 0dc1bfa | ✅ |
| G67: No end-to-end value chain proof | `full_value_chain_smoke` | Tier 1 — Full value chain smoke | 0dc1bfa | ✅ |
| G68: Cross-node gossip borrow | `two_node_gossip_borrow_cycle` | Tier 2 — Two-node gossip borrow cycle | 0dc1bfa | ✅ |
| G69: Settlement proof mock-only | `live_lightning_settle_real_api` (#[ignore]) | settlement-proof | 0dc1bfa | ✅ |
| G70–G72: Executor runbook, demo, CI gates | `full_value_chain_smoke` / `two_node_gossip_borrow_cycle` CI jobs | Tier 1, Tier 2 | 0dc1bfa | ✅ |

---

## Cycle 8 — MVP Hardening (Sprints 114–120)

**Arc:** 1000-cycle stability, operator UX, QUICKSTART  
**Closing commit:** [5e0bfd0](https://github.com/joaoalbertocambauva/URACE/commit/5e0bfd0)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G73: 1000-cycle stability | `cargo test -p urace --test stability_1000_cycles` | Tier 3 — 1000-cycle loop stability | 5e0bfd0 | ✅ |
| G74: Savings/cache metrics in status | `urace status --full` cache_hits, savings% | unit | 5e0bfd0 | ✅ |
| G75: QUICKSTART docs | `docs/QUICKSTART.md` present | Documentation | 5e0bfd0 | ✅ |
| G76: Cycle latency CI floor | `cycle_latency_under_ceiling` avg < 500ms | Tier 3 — Cycle latency floor | 5e0bfd0 | ✅ |
| G77: Interactive init default | `interactive-init` in default features | unit | 5e0bfd0 | ✅ |
| G78: Telemetry tail command | `urace telemetry --tail N` | unit | 5e0bfd0 | ✅ |
| G79: MVP criteria stated | `PROGRESS.md` Cycle 8 complete | Documentation | 5e0bfd0 | ✅ |

---

## Cycle 9 — Live Network Bootstrap (Sprints 121–127)

**Arc:** DNS seed, peer health monitor, NAT, CI gate  
**Closing commit:** [34a6a0a](https://github.com/joaoalbertocambauva/URACE/commit/34a6a0a)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G80: NAT type wired into P2P startup | `urace doctor` NAT check | network-discovery | 34a6a0a | ✅ |
| G81: DNS seed bootstrap fallback | `resolve_bootstrap_peers()` priority chain | network-bootstrap-smoke | 34a6a0a | ✅ |
| G82: Bootstrap node runbook | `scripts/bootstrap_node.sh --dry-run` | network-bootstrap-smoke | 34a6a0a | ✅ |
| G83: `urace status --network` | peers, NAT type, DHT size, remote cache | network-status-json | 34a6a0a | ✅ |
| G84: Peer health monitor | 30s health task re-pings stale peers | network-discovery | 34a6a0a | ✅ |
| G85: Real-UDP DHT discovery | `two_node_loopback_discovery` | network-discovery | 34a6a0a | ✅ |
| G86: Cycle 9 CI gate | `cycle-9-gate` depends on network-discovery, bootstrap-smoke, status-json | cycle-9-gate | 34a6a0a | ✅ |

---

## Cycle 10 — God File Decomposition (Sprints 128–132)

**Arc:** LoopContext, test extraction, CLI modules  
**Closing commit:** [dce7e0c](https://github.com/joaoalbertocambauva/URACE/commit/dce7e0c)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G87: runtime_loop/mod.rs too large | mod.rs < 1200 lines | file-size-gate | dce7e0c | ✅ |
| G88: Test block 68% of mod.rs | extracted `runtime_loop_tests.rs` | file-size-gate | dce7e0c | ✅ |
| G89: P2P logic in work_dispatch.rs | extracted `p2p_dispatch.rs` | file-size-gate | dce7e0c | ✅ |
| G90: main.rs mixes dispatch+logic | extracted 5 cli handler modules | file-size-gate | dce7e0c | ✅ |
| G91: Cycle 10 not in CI | `file-size-gate`, `clippy-refactor`, `cycle-10-gate` | cycle-10-gate | dce7e0c | ✅ |

---

## Cycle 11 — Real Settlement (Sprints 133–140)

**Arc:** Persistent Lightning node, EVM testnet, adversarial proof  
**Closing commit:** [e73fdea](https://github.com/joaoalbertocambauva/URACE/commit/e73fdea)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G92: Lightning disposable per-call node | `generate_invoice()` persistent adapter | settlement-proof | e73fdea | ✅ |
| G93: SettlementManager no lightning_adapter | `lightning_adapter` field + priority 2.5 | settlement-proof | e73fdea | ✅ |
| G94: No CLI payment confirmation poll | `pay` arm polls every 500ms up to 30s | settlement-proof | e73fdea | ✅ |
| G95: Invoice→pay→ledger not tested | `lightning_e2e_invoice_pay_ledger_env_gated` | settlement-proof | e73fdea | ✅ |
| G96: EVM not operator-deployable | `deploy_contract()`, `evm_testnet_deploy_env_gated` | settlement-proof | e73fdea | ✅ |
| G97: §62z + settlement not adversarially tested | `settlement_authority_gate` test | settlement-proof | e73fdea | ✅ |
| G98: Cycle 11 CI gate | `settlement-proof`, `cycle-11-gate` | cycle-11-gate | e73fdea | ✅ |

---

## Cycle 12 — Real Executor End-to-End (Sprints 141–147)

**Arc:** OpenHands CI harness, result cache, quality proof  
**Closing commit:** [9b64d59](https://github.com/joaoalbertocambauva/URACE/commit/9b64d59)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G99: Real executor test only 1 test | 4-test suite: dispatch, quality, requeue, mint | executor-proof | 9b64d59 | ✅ |
| G100: Result cache hit/eviction/TTL | `executor_result_cache` miss→hit, LRU-50, 1s TTL | executor-proof | 9b64d59 | ✅ |
| G101: No market clearing price oracle | `market_clearing_price()` median 300s window | executor-proof | 9b64d59 | ✅ |
| G102: Static savings baseline | `SavingsSource` enum + live market price blend | executor-proof | 9b64d59 | ✅ |
| G103: Feature index no DHT search | `dht_key_for_feature()` sha256 + `append_with_dht()` | executor-proof | 9b64d59 | ✅ |
| G104: Peer reputation not in status | `top_n_peers()` attestation top-5 in status | executor-proof | 9b64d59 | ✅ |
| G105: No operator goal templates | `TemplateStore` JSONL + `urace goals template-add` | executor-proof | 9b64d59 | ✅ |
| G106: No attestation threshold calibration | `attestation_threshold` in RuntimeConfig | executor-proof | 9b64d59 | ✅ |
| cycle-12-gate | `cycle-12-gate` depends on executor-proof | cycle-12-gate | 9b64d59 | ✅ |

---

## Cycle 13 — P2P Market Intelligence (Sprints 148–153)

**Arc:** Clearing price, DHT feature search, reputation  
**Closing commit:** [e1bef3e](https://github.com/joaoalbertocambauva/URACE/commit/e1bef3e)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| Market intelligence (G101–G106) | `cargo test --workspace` | unit | e1bef3e | ✅ |

---

## Cycle 14 — Operator Experience (Sprints 154–159)

**Arc:** Contributor setup, TUI network panel, advanced doctor  
**Closing commit:** [fe09cd5](https://github.com/joaoalbertocambauva/URACE/commit/fe09cd5)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G107: Silent P2P startup | `peer_count()` discovery wait loop | unit | fe09cd5 | ✅ |
| G108: TUI no P2P visibility | `NetworkStats` + Network panel | unit | fe09cd5 | ✅ |
| G109: Transient settlement errors silent | `SettlementError::Transient` retry 3× | unit | fe09cd5 | ✅ |
| G110: doctor local-only | 5 timeout-bounded network checks | unit | fe09cd5 | ✅ |
| G111: No MCP/CLI docs for integrators | `docs/api/MCP_TOOLS.md`, `CLI_REFERENCE.md` | Documentation | fe09cd5 | ✅ |

---

## Cycle 15 — Security Hardening (Sprints 160–163)

**Arc:** Adversarial tests, 10k-cycle load, partition recovery  
**Closing commit:** [a8312fe](https://github.com/joaoalbertocambauva/URACE/commit/a8312fe)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G112: Closed gaps no adversarial tests | 3 adversarial tests: §62z bypass, replay, fingerprint | unit | a8312fe | ✅ |
| G113: No concurrent load proof | 100 concurrent tokio tasks; p99 < 2s | unit | a8312fe | ✅ |

---

## Cycle 16 — Fragment/Set-Composition Layer (Sprints 164–175)

**Arc:** Shamir sharding, borrow-gated reassembly  
**Closing commit:** [8c27219](https://github.com/joaoalbertocambauva/URACE/commit/8c27219)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G114: No N-of-M atom fragmentation | `fragment_atom()` Shamir GF(256) | feature-fragment-proof | 8c27219 | ✅ |
| G115: Fragment DHT storage unimplemented | `FragmentStore` with KademliaTable | feature-fragment-proof | 8c27219 | ✅ |
| G116: `acquire()` no equity proof | `acquire()` returns `ReassemblyKey` | feature-set-composition | 8c27219 | ✅ |
| G117: Reconstruction not gated on equity | `reconstruct_atom_gated()` requires valid key | feature-fragment-proof | 8c27219 | ✅ |
| G118: No shard availability proof | SHA-384 per-shard commitments | feature-fragment-proof | 8c27219 | ✅ |
| G119: No set composition API | `FeatureSet`, `compose_features()` sha384 | feature-set-composition | 8c27219 | ✅ |
| G120: Set pricing manipulation | 90% market floor anti-manipulation | feature-set-composition | 8c27219 | ✅ |
| G121: No set-level atomic borrow | `borrow_set()` all-or-rollback | feature-set-composition | 8c27219 | ✅ |
| G122: Fragment layer unreachable | `urace features compose`, `borrow-set` CLI | feature-adversarial | 8c27219 | ✅ |
| G123: Fragment security untested adversarially | 4 adversarial tests in `feature_economy_adversarial` | feature-adversarial | 8c27219 | ✅ |
| G124: No CI coverage for fragment/set | `feature-fragment-proof`, `feature-set-composition`, `feature-adversarial`, `cycle-16-gate` | cycle-16-gate | 8c27219 | ✅ |
| G125: Feature economy undocumented | `docs/FEATURE_ECONOMY.md` | Documentation | 8c27219 | ✅ |

---

## Cycle 17 — Operator Intent + Economic Coherence (Sprints 176–183)

**Arc:** NL propose, outcome mining, mint feedback  
**Closing commit:** [c5dd28f](https://github.com/joaoalbertocambauva/URACE/commit/c5dd28f)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G126: No freeform intent input | `IntentParser::parse()` scope/priority/subtasks | intent-proof | c5dd28f | ✅ |
| G127: Subtask hints not passed to executor | `SubtaskSpec` with version_hint/sla_ms | intent-proof | c5dd28f | ✅ |
| G128: Executor outcome hints never become goals | `OutcomeMiner::mine()` + `AutoGoalEngine::suggest_from_outcomes()` | self-improvement-proof | c5dd28f | ✅ |
| G129: Repeated failures not escalated | `FailurePatternDetector` per-scope consecutive threshold=3 | self-improvement-proof | c5dd28f | ✅ |
| G130: No cross-cycle learning | `GoalLearner` scope weights persist each cycle | self-improvement-proof | c5dd28f | ✅ |
| G131: Savings/quality not wired to mint | `adjust_mint_rate()` + `mint_amount_with_quality()` | economic-feedback-proof | c5dd28f | ✅ |
| G132: Feature equity adoption disconnected | `FeatureBorrowed` event boosts goal priority; geometric mean fallback | economic-feedback-proof | c5dd28f | ✅ |
| G133: Cycle 17 CI gate | `intent-proof`, `self-improvement-proof`, `economic-feedback-proof`, `cycle-17-gate` | cycle-17-gate | c5dd28f | ✅ |

---

## Cycle 18 — UX Wiring (Sprints 184–189)

**Arc:** Daemon mutations, TUI live events, CLI §62z help  
**Closing commit:** [442e248](https://github.com/joaoalbertocambauva/URACE/commit/442e248)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G134: RuntimeHandle not wired into Axum | `AppState::runtime_handle`; `/api/vitals` live | ux-live-events | 442e248 | ✅ |
| G135: TUI no live event bridge | `TuiEvent` enum + `handle_runtime_event()` | ux-live-events | 442e248 | ✅ |
| G136: WorkList/WorkBid unreachable | early-dispatch bypasses goal_store check | ux-daemon-mutations | 442e248 | ✅ |
| G137: Web UI reads state files not daemon | `live_goal_count` from `VitalsQuery` | ux-live-events | 442e248 | ✅ |
| G138: §62z failures undocumented in CLI | `long_about` on Propose/Settle/Run/Github; `cli_help_shows_authority_scope` test | ux-cli-help | 442e248 | ✅ |
| G139: Cycle 18 CI gate | `ux-daemon-mutations`, `ux-live-events`, `ux-cli-help`, `cycle-18-gate` | cycle-18-gate | 442e248 | ✅ |

---

## Cycle 19 — EVM + Lightning Production Rails (Sprints 190–196)

**Arc:** Testnet, retry, adversarial settlement proof  
**Closing commit:** [e688f7c](https://github.com/joaoalbertocambauva/URACE/commit/e688f7c)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G140: Lightning credentials never validated | `connect_testnet()` + `ping()` + `SettlementHealth` | settlement-adversarial | e688f7c | ✅ |
| G141: Invoice→pay→ledger not proven on testnet | `lightning_e2e_invoice_pay_ledger_env_gated` | lightning-proof (advisory) | e688f7c | ✅ |
| G142: EVM no public testnet path | `--network` flag + `deploy_contract()` on adapter | evm-proof (advisory) | e688f7c | ✅ |
| G143: EVM receipt no retry/gas/insufficient funds | `poll_receipt_with_retry()`, `estimate_gas_price()` | settlement-adversarial | e688f7c | ✅ |
| G144: No operator UI for settlement rail | `urace settle configure --rail` + web POST | settlement-adversarial | e688f7c | ✅ |
| G145: Settlement trust no combined adversarial | `try_settle()` lock + 5-test `settlement_combined_proof` | settlement-adversarial | e688f7c | ✅ |
| G146: Cycle 19 CI gate | `settlement-adversarial`, `cycle-19-gate` | cycle-19-gate | e688f7c | ✅ |

---

## Cycle 20 — Real Network Genesis (Sprints 197–200)

**Arc:** Bootstrap node deploy, DNS TXT, first external borrow  
**Closing commit:** [3025ae5](https://github.com/joaoalbertocambauva/URACE/commit/3025ae5)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G147: No production bootstrap node | `urace network bootstrap-node start/status/addr` | network-genesis-bootstrap | 3025ae5 | ✅ |
| G148: DNS seed no live TXT test | `dns_seed_resolves_to_live_bootstrap_peer` (#[ignore]) | dns-seed-live (advisory) | 3025ae5 | ✅ |
| G149: Cross-node borrow not proven | `two_node_external_borrow_transfers_ucr` (#[ignore]) | external-borrow-proof (advisory) | 3025ae5 | ✅ |
| G150: Cycle 20 CI gate | `network-genesis-bootstrap`, `cycle-20-gate` | cycle-20-gate | 3025ae5 | ✅ |

---

## Cycle 21 — LLM-Native Intent (Sprints 201–204)

**Arc:** Claude intent parser, confidence threshold, dry-run  
**Closing commit:** [3025ae5](https://github.com/joaoalbertocambauva/URACE/commit/3025ae5)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G151: IntentParser heuristic-only | `ClaudeIntentParser::parse()` via Anthropic API | intent-llm-proof (advisory) | 3025ae5 | ✅ |
| G152: No confidence score or correction path | `clarification_question` on `ParsedIntent`; CONFIDENCE_THRESHOLD=0.7 | intent-clarification-proof | 3025ae5 | ✅ |
| G153: No operator confirmation before goal | `--dry-run` flag on ProposeArgs | propose-dry-run-proof | 3025ae5 | ✅ |
| G154: Cycle 21 CI gate | `intent-clarification-proof`, `propose-dry-run-proof`, `cycle-21-gate` | cycle-21-gate | 3025ae5 | ✅ |

---

## Cycle 22 — On-Chain Token Economics (Sprints 205–209)

**Arc:** UCR ERC20, withdraw bridge, Transfer events  
**Closing commit:** [3025ae5](https://github.com/joaoalbertocambauva/URACE/commit/3025ae5)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G155: No on-chain UCR ERC20 | `ucr_erc20_contract_deploy` test | ucr-erc20-deploy-proof | 3025ae5 | ✅ |
| G156: No `urace withdraw` command | `handle_withdraw` §62z-gated; `withdraw` test | withdraw-proof | 3025ae5 | ✅ |
| G157: Transfer events not monitored | `poll_transfer_events()` + reputation boost | onchain-transfer-proof | 3025ae5 | ✅ |
| G158: `urace token` absent | `Token { cmd: TokenCommands }` dispatcher | unit | 3025ae5 | ✅ |
| G159: Cycle 22 CI gate | `ucr-erc20-deploy-proof`, `withdraw-proof`, `onchain-transfer-proof`, `cycle-22-gate` | cycle-22-gate | 3025ae5 | ✅ |

---

## Cycle 23 — Production Hardening (Sprints 210–214)

**Arc:** Prometheus metrics, 3-region mesh, cargo-dist  
**Closing commit:** [3025ae5](https://github.com/joaoalbertocambauva/URACE/commit/3025ae5)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G160: Real OpenHands never in CI | `openhands_real_integration_goal_dispatch` (#[ignore]) | openhands-real-proof (advisory) | 3025ae5 | ✅ |
| G161: No Prometheus metrics | `GET /metrics` text format; ucr_balance/cycle_count/cache_hits/peer_count | prometheus-metrics-proof | 3025ae5 | ✅ |
| G162: Single bootstrap node | 3-region mesh runbook `docs/BOOTSTRAP_MESH.md` | network-bootstrap-smoke | 3025ae5 | ✅ |
| G163: Must build from source | `[workspace.metadata.dist]` cargo-dist config | binary-release-proof | 3025ae5 | ✅ |
| G164: Cycle 23 CI gate | `prometheus-metrics-proof`, `binary-release-proof`, `cycle-23-gate` | cycle-23-gate | 3025ae5 | ✅ |

---

## Cycle 25 — DRY/KISS Refactor (Sprints 215–218)

**Arc:** AppendStore, RailHandler, TextExtractor, dispatch split  
**Closing commit:** [3025ae5](https://github.com/joaoalbertocambauva/URACE/commit/3025ae5)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| AppendStore trait | `cargo test -p urace-state -- append_store` | append-store-proof | 3025ae5 | ✅ |
| TextExtractor DRY | `cargo test -p urace-goals -- text_extractor` | text-extractor-proof | 3025ae5 | ✅ |
| work_dispatch.rs under 650 lines | `wc -l work_dispatch.rs < 650` | work-dispatch-size-proof | 3025ae5 | ✅ |
| Cycle 25 CI gate | `append-store-proof`, `text-extractor-proof`, `work-dispatch-size-proof`, `cycle-25-gate` | cycle-25-gate | 3025ae5 | ✅ |

---

## Cycle 24 — Network Effects Activation (Sprints 219–222)

**Arc:** Market browse, staking, mainnet Lightning  
**Closing commit:** [3025ae5](https://github.com/joaoalbertocambauva/URACE/commit/3025ae5)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| G165: No live capability marketplace | `cargo test -p urace --lib -- market_browse` | market-browse-proof | 3025ae5 | ✅ |
| G166: Reputation staking design-only | `stake_collateral()` + `SybilGate::check_and_record_collateral()` | stake-proof | 3025ae5 | ✅ |
| G167: No mainnet Lightning path | `LightningNetwork::Mainnet` + `connect_mainnet()` | mainnet-lightning-proof | 3025ae5 | ✅ |
| G168: Cycle 24 CI gate | `market-browse-proof`, `stake-proof`, `mainnet-lightning-proof`, `cycle-24-gate` | cycle-24-gate | 3025ae5 | ✅ |

---

## Cycles 26–40 — Governance through Production Release Gate (Sprints 223–282)

These cycles were planned before the Cycle 41–47 work was merged. They are listed in PROGRESS.md as 🔲 Planned; gap IDs are assigned in CLAUDE.md but the implementations land in a later work stream.

| Cycle | Arc | CI Gate | Status |
|-------|-----|---------|--------|
| 26 | Governance Kernel Activation | cycle-26-gate | 🔲 |
| 27 | Crash Recovery & Lifecycle Completeness | cycle-27-gate | 🔲 |
| 28 | Goal Provenance | cycle-28-gate | 🔲 |
| 29 | KPI, Metrics & ROI | cycle-29-gate | 🔲 |
| 30 | Autonomous Product Intelligence | cycle-30-gate | 🔲 |
| 31 | OpenTelemetry Activation | cycle-31-gate | 🔲 |
| 32 | OpenHands Hardening | cycle-32-gate | 🔲 |
| 33 | Cedar/OPA Policy Adapter | cycle-33-gate | 🔲 |
| 34 | in-toto + Sigstore Provenance | cycle-34-gate | 🔲 |
| 35 | CLI Completion & Dead Code | cycle-35-gate | 🔲 |
| 36 | Coherence & Config Consolidation | cycle-36-gate | 🔲 |
| 37 | Temporal Lifecycle Durability | cycle-37-gate | 🔲 |
| 38 | Mesh-LLM + LangGraph + Olas | cycle-38-gate | 🔲 |
| 39 | SPIFFE/SPIRE + immudb + OpenBao | cycle-39-gate | 🔲 |
| 40 | Production Release Gate | cycle-40-gate | 🔲 |

---

## Cycle 41 — Executor Taxonomy & I/O Safety (Sprints 283–287)

**Arc:** ExecutorClass enum, NativeProcess injection fix, per-class validation, input schema enforcement  
**Closing commit:** [cac150a](https://github.com/joaoalbertocambauva/URACE/commit/cac150a)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| [G172](sprints/2026-12-13-sprint-283-executor-class-enum.md) — ExecutorClass enum, TrustLevel, per-class RetryPolicy | `cargo test -p urace-executor -- executor_class trust_level` | executor-taxonomy | cac150a | ✅ |
| [G173](sprints/2026-12-13-sprint-284-nativeprocess-shell-injection.md) — NativeProcess shell injection via `sh -c` | `cargo test -p urace-executor -- injection_fix` | executor-taxonomy | cac150a | ✅ |
| [G174](sprints/2026-12-13-sprint-285-per-class-output-validation.md) — No per-class output validation | `cargo test -p urace-executor -- per_class_validation` | executor-taxonomy | cac150a | ✅ |
| [G175](sprints/2026-12-13-sprint-286-executor-input-schema-validation.md) — No executor input schema validation | `cargo test -p urace-executor -- input_schema` | executor-taxonomy | cac150a | ✅ |
| [G176](sprints/2026-12-13-sprint-287-cycle-41-ci-gate.md) — Cycle 41 CI gate | `cycle-41-gate` depends on release-gate + executor-taxonomy | cycle-41-gate | cac150a | ✅ |

---

## Cycle 42 — Cost & Goal Provenance (Sprints 288–294)

**Arc:** CostType enum, TriggerChain, market_signal_id, `urace goals trace`, KPI ROI queries  
**Closing commit:** [285294f](https://github.com/joaoalbertocambauva/URACE/commit/285294f)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| [G177](sprints/2026-12-13-sprint-288-cost-type-enum-provenance-fields.md) — `CostRecord` has no cost_type, executor_class, goal_id | `cargo test -p urace-cost -- cost_type provenance` | cost-provenance-proof | 285294f | ✅ |
| [G178](sprints/2026-12-13-sprint-289-savings-credit-provenance.md) — `SavingsRecord` has no goal_id or executor_class | `cargo test -p urace-cost -- cost_type provenance` | cost-provenance-proof | 285294f | ✅ |
| [G179](sprints/2026-12-13-sprint-289-savings-credit-provenance.md) — `CreditEntry` has no cost_type or trigger_chain_id | `cargo test -p urace-cost -- cost_type provenance` | cost-provenance-proof | 285294f | ✅ |
| [G180](sprints/2026-12-13-sprint-290-trigger-chain-market-signal-on-goal.md) — `Goal` has no TriggerChain or market_signal_id | `cargo test -p urace-goals -- trigger_chain market_signal` | goal-provenance-proof | 285294f | ✅ |
| [G181](sprints/2026-12-13-sprint-291-provenance-settlement-reputation.md) — Provenance not threaded through settlement and reputation | `cargo test -p urace-goals -- trigger_chain market_signal` | goal-provenance-proof | 285294f | ✅ |
| [G182](sprints/2026-12-13-sprint-292-goals-trace-command.md) — No `urace goals trace` command | `cargo test -p urace --lib -- goals_trace` | kpi-queries-proof | 285294f | ✅ |
| [G183](sprints/2026-12-13-sprint-293-kpi-roi-queries.md) — No KPI ROI queries from provenance data | `cargo test -p urace --lib -- kpi_roi savings_by_class` | kpi-queries-proof | 285294f | ✅ |
| [G184](sprints/2026-12-13-sprint-294-cycle-42-ci-gate.md) — Cycle 42 CI gate | `cycle-42-gate` depends on release-gate + 3 proof jobs | cycle-42-gate | 285294f | ✅ |

---

## Cycle 43 — Executor Unavailability Hardening (Sprints 295–299)

**Arc:** Request timeout, proactive token budget, per-class events, resilience config block  
**Closing commit:** [4ac571e](https://github.com/joaoalbertocambauva/URACE/commit/4ac571e)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| [G185](sprints/2026-12-13-sprint-295-openhands-request-timeout.md) — OpenHands adapter no request timeout | `cargo test -p urace-executor -- timeout` | executor-hardening-proof | 4ac571e | ✅ |
| [G186](sprints/2026-12-13-sprint-296-proactive-token-budget.md) — Token budget not checked proactively | `cargo test -p urace-cost -- token_budget` | token-budget-proof | 4ac571e | ✅ |
| [G187](sprints/2026-12-13-sprint-297-executor-unavailable-events.md) — ExecutorUnavailable events not emitted per class | `cargo test -p urace --lib -- executor_unavailable_event` | resilience-config-proof | 4ac571e | ✅ |
| [G188](sprints/2026-12-13-sprint-298-resilience-config-block.md) — Circuit breaker threshold and retry stages hardcoded | `cargo test -p urace --lib -- circuit_breaker_config retry_config` | resilience-config-proof | 4ac571e | ✅ |
| [G189](sprints/2026-12-13-sprint-299-cycle-43-ci-gate.md) — Cycle 43 CI gate | `cycle-43-gate` depends on release-gate + 3 proof jobs | cycle-43-gate | 4ac571e | ✅ |

---

## Cycle 44 — Auto-tuning & Market Intelligence (Sprints 300–306)

**Arc:** AutoTuneConfig, adaptive quality/timeout/concurrency, market price → goal priority  
**Closing commit:** [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| [G190](sprints/2026-12-13-sprint-300-auto-tune-config-block.md) — `AutoTuneConfig` block absent | `cargo test -p urace --lib -- auto_tune_config` | auto-tune-proof | 3767d7a | ✅ |
| [G191](sprints/2026-12-13-sprint-301-adaptive-quality-threshold.md) — `quality_threshold` static | `cargo test -p urace --lib -- adaptive_quality` | auto-tune-proof | 3767d7a | ✅ |
| [G192](sprints/2026-12-13-sprint-302-adaptive-timeout-concurrency.md) — `stuck_goal_timeout` and `max_concurrent_tasks` static | `cargo test -p urace --lib -- adaptive_timeout` | auto-tune-proof | 3767d7a | ✅ |
| [G193](sprints/2026-12-13-sprint-303-market-price-goal-priority.md) — WorkMarket market price not wired into goal priority | `cargo test -p urace-work --lib -- market_signal` | market-intelligence-proof | 3767d7a | ✅ |
| [G194](sprints/2026-12-13-sprint-304-auto-tuner-config.md) — AutoTuner decay and prior_weight hardcoded | `cargo test -p urace --lib -- auto_tune_config` | auto-tune-proof | 3767d7a | ✅ |
| [G195](sprints/2026-12-13-sprint-305-hardcoded-constants-to-config.md) — Hardcoded constants not in config | `cargo test -p urace-executor --lib -- output_validator_config` | config-completeness-proof | 3767d7a | ✅ |
| [G196](sprints/2026-12-13-sprint-306-cycle-44-ci-gate.md) — Cycle 44 CI gate | `cycle-44-gate` depends on release-gate + 3 proof jobs | cycle-44-gate | 3767d7a | ✅ |

---

## Cycle 45 — Intent Resilience & Semantic Safety (Sprints 307–311)

**Arc:** Fallback LLM, LLMApi adapter, semantic injection detection, per-class input sanitization  
**Closing commit:** [4a0c838](https://github.com/joaoalbertocambauva/URACE/commit/4a0c838)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| [G197](sprints/2026-12-13-sprint-307-fallback-llm-intent.md) — Intent parser falls to heuristic on API failure; no fallback LLM | `cargo test -p urace-goals --lib -- fallback_llm intent_heuristic_last_resort` | intent-resilience-proof | 4a0c838 | ✅ |
| [G198](sprints/2026-12-13-sprint-308-llm-api-executor-adapter.md) — `ExecutorClass::LLMApi` no live adapter | `cargo test -p urace-adapters --lib -- llm_api` | llm-api-adapter-proof | 4a0c838 | ✅ |
| [G199](sprints/2026-12-13-sprint-309-semantic-injection-detection.md) — Semantic injection not detected in executor outputs | `cargo test -p urace-executor --lib -- semantic_injection` | io-safety-proof | 4a0c838 | ✅ |
| [G200](sprints/2026-12-13-sprint-310-input-sanitizer-per-class.md) — Goal-derived executor inputs not sanitized per class | `cargo test -p urace-executor --lib -- input_sanitizer` | io-safety-proof | 4a0c838 | ✅ |
| [G201](sprints/2026-12-13-sprint-311-cycle-45-ci-gate.md) — Cycle 45 CI gate | `cycle-45-gate` depends on release-gate + 3 proof jobs | cycle-45-gate | 4a0c838 | ✅ |

---

## Cycle 46 — Infrastructure Gaps (Sprints 312–321)

**Arc:** urace-config crate, replayability, audit export, OTel bridge, in-toto chain, feature registration, anti-thrashing, P2P market KPI, schema migration  
**Closing commit:** [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| [G202](sprints/2026-12-13-sprint-312-urace-config-shared-crate.md) — `urace-config` shared crate absent | `cargo test -p urace-config -- all_config_fields_have_serde_defaults` | urace-config-proof | a90021a | ✅ |
| [G203](sprints/2026-12-13-sprint-312-urace-config-shared-crate.md) — `SettlementJournalReader` absent | `cargo build -p urace-executor -p urace-goals -p urace-work` | config-build-proof | a90021a | ✅ |
| [G204](sprints/2026-12-13-sprint-313-replayability.md) — No journal-driven replayability | `cargo test -p urace-ledger --lib -- replay_range` | ledger-replay-proof | a90021a | ✅ |
| [G205](sprints/2026-12-13-sprint-314-audit-log-export.md) — No audit log export | `cargo test -p urace-ledger --lib -- migrate_adds_missing_fields` | ledger-replay-proof | a90021a | ✅ |
| [G206](sprints/2026-12-13-sprint-315-otel-provenance-bridge.md) — OTel spans not enriched with provenance fields | `cargo test -p urace-adapters --lib -- dispatch_span_carries_goal_id` | otel-span-proof | a90021a | ✅ |
| [G207](sprints/2026-12-13-sprint-316-intoto-trigger-chain-bridge.md) — `TriggerChain` not bridged to in-toto link sequence | `cargo test -p urace-adapters --lib -- link_record_includes_trigger_chain` | intoto-chain-proof | a90021a | ✅ |
| [G208](sprints/2026-12-13-sprint-317-feature-gated-class-registration.md) — LangGraph/Mesh-LLM/Olas not registered in `ExecutorRegistry` | `cargo build -p urace-executor -p urace-goals -p urace-work` | config-build-proof | a90021a | ✅ |
| [G209](sprints/2026-12-13-sprint-318-auto-tune-anti-thrashing.md) — Auto-tune has no anti-thrashing mechanism | `cargo test -p urace --lib -- auto_tune_config` | auto-tune-proof (cycle 44) | a90021a | ✅ |
| [G210](sprints/2026-12-13-sprint-319-p2p-market-kpi.md) — No P2P market KPI command | `cargo test -p urace-work --lib -- bid_volume clearing_price_history` | market-kpi-proof | a90021a | ✅ |
| [G211](sprints/2026-12-13-sprint-320-schema-versioning-migration.md) — JSONL schema versioning absent | `cargo test -p urace-ledger --lib -- migrate_adds_missing_fields` | ledger-replay-proof | a90021a | ✅ |
| [G212](sprints/2026-12-13-sprint-320-schema-versioning-migration.md) — `RuntimeConfig` blocks lack `#[serde(default)]` audit | `cargo test -p urace-config -- all_config_fields_have_serde_defaults` | urace-config-proof | a90021a | ✅ |
| [G220](sprints/2026-12-13-sprint-321-cycle-46-ci-gate.md) — Cycle 46 CI gate | `cycle-46-gate` depends on release-gate + 6 proof jobs | cycle-46-gate | a90021a | ✅ |

---

## Cycle 47 — Agnostic Executor + AIAgent Hybrid (Sprints 322–329)

**Arc:** Executor trait, ClaudeAgentAdapter, CodexAdapter, capability profiles, HybridAIAgentRouter, scope pinning, LLMApi agnostic router  
**Closing commit:** [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d)

| Gap | Proof | CI Job | Commit | Status |
|-----|-------|--------|--------|--------|
| [G213](sprints/2026-12-13-sprint-322-executor-trait-agnostic-interface.md) — No agnostic `Executor` trait | `cargo test -p urace-executor --lib -- executor_trait` | executor-trait-proof | 22dfd6d | ✅ |
| [G214](sprints/2026-12-13-sprint-323-claude-agent-adapter.md) — `ClaudeAgentAdapter` absent | `cargo test -p urace-executor --lib -- executor_trait` | executor-trait-proof | 22dfd6d | ✅ |
| [G215](sprints/2026-12-13-sprint-324-codex-adapter.md) — `CodexAdapter` absent | `cargo test -p urace-executor --lib -- executor_trait` | executor-trait-proof | 22dfd6d | ✅ |
| [G216](sprints/2026-12-13-sprint-325-agent-capability-profiles.md) — No `AgentCapabilityProfile` | `cargo test -p urace-executor --lib -- profile_registry` | profile-registry-proof | 22dfd6d | ✅ |
| [G217](sprints/2026-12-13-sprint-326-hybrid-ai-agent-router.md) — `HybridAIAgentRouter` absent | `cargo test -p urace-executor --lib -- hybrid_router_selects_correctly subtask_routes_independently` | hybrid-router-proof | 22dfd6d | ✅ |
| [G218](sprints/2026-12-13-sprint-327-per-scope-executor-pinning.md) — No per-scope executor class pinning | `cargo test -p urace --lib -- executor_pin_overrides_router` | executor-pin-proof | 22dfd6d | ✅ |
| [G219](sprints/2026-12-13-sprint-328-llm-api-agnostic-adapter.md) — LLMApi class no agnostic multi-backend adapter | `cargo test -p urace-adapters --lib -- llm_router_uses_first_available` | llm-router-proof | 22dfd6d | ✅ |
| [G221](sprints/2026-12-13-sprint-329-cycle-47-ci-gate.md) — Cycle 47 CI gate | `cycle-47-gate` depends on cycle-46-gate + 5 proof jobs | cycle-47-gate | 22dfd6d | ✅ |
