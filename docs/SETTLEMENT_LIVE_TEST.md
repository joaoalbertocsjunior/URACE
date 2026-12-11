# Running the live settlement test

The live settlement test proves that money moves through a real Lightning API (Strike sandbox).
It is feature-gated and skips silently when credentials are absent, so CI stays green.

## Prerequisites

1. Create a Strike sandbox account at https://dashboard.strike.me (switch to sandbox mode).
2. Generate an API key from the sandbox dashboard.
3. Generate a test BOLT-11 invoice for a small amount (1–10 msat) from the sandbox dashboard.

## Running

```sh
STRIKE_API_KEY=sk_test_... \
STRIKE_TEST_INVOICE=lnbc... \
cargo test -p urace-settlement --features live_settlement_test -- live_lightning_settle_real_api
```

Expected output:
```
test live::live_lightning_settle_real_api ... ok
live settlement tx_hash: Some("...")
```

## CI behaviour

The feature `live_settlement_test` is not compiled in normal CI runs (`cargo test --workspace`).
The test skips silently when `STRIKE_API_KEY` or `STRIKE_TEST_INVOICE` are absent, so it is
safe to run with the feature enabled without credentials.

---

## Two-node ldk-node Regtest round-trip

Proves Node A can pay Node B over a local Regtest network using the persistent
`LightningSettlementAdapter` (Sprint 135).

### Prerequisites

A local Regtest environment with a funded channel between two nodes.

### Running

```sh
cargo test -p urace-settlement --test lightning_roundtrip -- --ignored
```

Expected output:
```
test roundtrip::lightning_two_node_roundtrip_payment ... ok
```

### lightning_node_dir

The adapters write node state to temp directories. Set `lightning_node_dir` in operator config
to a persistent path for production deployments.

---

## End-to-end ldk-node with CreditLedger proof

Proves invoice → payment → `check_payment()` → ledger credit (Sprint 136).

### Running

```sh
LIGHTNING_TESTNET=1 cargo test -p urace-settlement --test lightning_e2e_env_gated
```

Expected output:
```
test e2e::lightning_e2e_with_credit_ledger ... ok
```

---

## EVM testnet transfer proof

Proves a real ERC-20 transfer submits and confirms on Polygon Mumbai (Sprint 138).

### Prerequisites

1. Run `scripts/deploy_evm_testnet.sh` to populate `/tmp/evm_testnet.env`.
2. Fund the sender address with testnet MATIC and tokens.

### Running

```sh
source /tmp/evm_testnet.env
EVM_PRIVATE_KEY=0x... cargo test -p urace-settlement --test evm_testnet_e2e -- --ignored
```

Expected output:
```
test evm_testnet_transfer_to_receipt ... ok
confirmed: status=0x1
```
