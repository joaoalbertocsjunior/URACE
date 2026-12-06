# CHANGELOG

All notable changes to URACE are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## Unreleased (pre-release 0.1.0)

### Added — Core runtime (Sprints 1–50)

- §62z authority gate: every qualifying action (spend, transfer, goal creation) requires
  an `AuthorityConfig`-backed confirmation. Reserved phrases trigger hard rejection.
- Append-only HMAC-chained audit ledger (`journal.rs`) — rows never deleted or mutated.
- UCR credit ledger with per-peer balance and HMAC-chained sequence integrity.
- Executor sandbox: seccomp filter on Linux; `assert_sandbox_active` enforces it.
- Config validation with hard/soft error separation and actionable fix messages.
- Two-phase upgrade: exit 75 = re-validate, exit 76 = one retry.
- Settlement rails: `none`, `managed_lightning`, `evm` (stub), `mesh_llm_passthrough`.
- Settlement fingerprint guard — startup aborts on unauthorized rail/key change.
- UCR mint on qualified goal completion (`score_delta > 0`, stub-planner suppression).
- `BudgetWindow` rolling-window authority operations gate.

### Added — P2P network (Sprints 51–91)

- Kademlia DHT routing table with K-bucket structure and XOR distance.
- Sybil admission gate: collateral staking (`check_and_record_collateral`).
- Cartel guard with `RegistrationTimeLock` (300 s before registration counts).
- Peer circuit breaker: 3 consecutive failures → open; 60 s → half-open.
- P2P task routing: competitive bid broadcast, `RPC_TIMEOUT_SECS` collection.
- Gossip asset announcement (`AssetAnnouncement` message, `remote_asset_cache`).
- Market clearing price with 1 % epsilon (`market_clear`).
- UCR transfer on P2P borrow accept; replay guard on bid requests.
- Empirical cost savings ≥ 30 % over real UDP (CI-enforced).
- Asset registry with publish/borrow protocol and `FeatureIndex` JSONL view.
- DHT feature store: `KademliaTable::store/get`, gossip→DHT write, DHT-first routing.
- Tier 2 E2E smoke test: two-node full borrow cycle with UCR transfer.
- P2P integration CI gate (`p2p_integration_test` feature).

### Added — Operator experience (Sprints 92–105)

- Safe mode: Balanced autonomy, `$1/day` budget ceiling, `--safe` flag.
- Daily budget reset: 24 h rolling window, `spend_history.jsonl` archive.
- 24 h heartbeat file (`state/heartbeat`) written every cycle.
- Shutdown sentinel (`state/shutdown`) for clean daemon exit.
- `urace init` non-interactive wizard (`--non-interactive`, `--safe`, `--api-key`).
- `urace status --full`: multi-section operator dashboard with today/yesterday spend.
- `urace audit tail/filter/verify`: HMAC integrity check and pretty-print format.
- Operator-defined goal templates (`goal_templates` in `config.yaml`).
- `urace work clear-quarantine <task_id>`: unblock policy-quarantined tasks.
- Actionable error messages with `→ Fix:` suggestions on all CLI error paths.
- `--cycles N` / `--max-cycles N` flag: daemon exits after exactly N cycles.
- Tier 3 smoke test: 100-cycle safe-mode simulation, budget/goal/heartbeat invariants.
- 10-minute onboarding script (`scripts/onboarding_test.sh`) with CI gate.

### Security

- §62z financial-scope exemption: `settlement` and `financial` scopes require
  `financial_operations` delegation even under `Autonomy::Full`.
- Settlement fingerprint guard prevents unauthorized rail substitution.
- EVM nonce=0 footgun fixed: `build_signed_erc20_tx_raw` takes explicit nonce/chain_id.
- Journal integrity verified at read via `seq_monotonic` gap detection.
- MCP tools mapped per-tool to §62z scopes (`authority_scope_for_tool()`).
- Non-Linux sandbox silent skip closed: `assert_sandbox_active` enforces seccomp.
- Fake savings baseline closed: `record_call_with_baseline` uses pricing table.

### Changed

- `RuntimeConfig::safe_mode()` preset: safe mode + $1 daily ceiling + no auto-deploy.
- `KademliaTable` now carries an in-memory DHT value store for feature discovery.
- `CostRecord` gains `at_unix: u64` for time-window budget queries.

---

## Notes for crates.io release

Publishing the `urace` binary to crates.io requires all workspace dependencies
(`urace-audit`, `urace-authority`, `urace-cost`, etc.) to be published first in
dependency order. The `sources` external dependency must also be released on crates.io.
Run `cargo publish --dry-run --allow-dirty -p urace` to verify packaging once all
transitive deps are available.
