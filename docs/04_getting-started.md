# Getting Started: Build, Run, and Explore

← [Economics](03_economics.md)

---

## Before you begin

URACE is a Rust project. You need:
- **Rust toolchain** — install at [rustup.rs](https://rustup.rs)
- **Git** — for cloning and version control
- A terminal

You do NOT need:
- A blockchain node
- A cloud account
- Any external services (for local/single-node use)

---

## Step 1: Build the project

```bash
cd core
cargo build -j1
```

First build takes several minutes — it's downloading and compiling all dependencies. Subsequent builds are much faster.

**What "build succeeded" means:** Every crate compiled without errors. The binary at `target/debug/urace` is ready.

---

## Step 2: Run the tests

```bash
cd core
cargo test --lib -j1
```

You should see hundreds of tests pass. This confirms the core logic is working correctly on your machine.

**What the tests cover:** Every major subsystem — authority, ledger, economics, P2P, executor, artifacts, composition, settlement — has unit tests that verify its logic works as designed.

---

## Step 3: Initialize and run URACE in solo mode

Solo mode runs the full URACE system without connecting to any P2P network. The `init` command sets up a local configuration in one step.

```bash
# Initialize solo-mode config (creates ~/.urace/config.yaml and a node keypair)
./target/debug/urace init --solo

# Then start the daemon
./target/debug/urace run --solo
```

What you'll see:
- The runtime starting up
- Authority initialization
- Ledger loading (or creating a fresh one)
- The system waiting for work

Solo mode skips P2P quorum — a single self-attestation is sufficient for acceptance. This lets you explore the full governance loop on one machine without needing other nodes.

---

## Step 4: Inspect the ledger

URACE stores its state in a SQLite database. You can read it directly with any SQLite browser:

```bash
# Install sqlite3 if not present
sudo apt install sqlite3

# Open the ledger (adjust path based on your config)
sqlite3 state/state.json
```

Useful queries:
```sql
-- What's in the ledger?
.tables

-- View economic events
SELECT * FROM economic_events ORDER BY timestamp DESC LIMIT 20;

-- View contribution claims
SELECT * FROM contribution_claims;

-- View accepted artifacts
SELECT * FROM artifacts WHERE state = 'accepted';
```

**To view without protection (test/dev environment):** The ledger file is a plain SQLite database when running locally. All records are readable. HMAC signatures protect integrity but don't encrypt content — you can read everything.

---

## Step 5: Simulate a network on one machine

You can run multiple URACE nodes on a single machine by giving each a different port and state directory:

### Terminal 1 — Node A (bootstrap node)
```bash
mkdir -p /tmp/urace-node-a
./target/debug/urace \
  --state-dir /tmp/urace-node-a \
  --listen 127.0.0.1:7001 \
  --node-name node-a
```

### Terminal 2 — Node B (connects to A)
```bash
mkdir -p /tmp/urace-node-b
./target/debug/urace \
  --state-dir /tmp/urace-node-b \
  --listen 127.0.0.1:7002 \
  --bootstrap 127.0.0.1:7001 \
  --node-name node-b
```

### Terminal 3 — Node C (connects to A or B)
```bash
mkdir -p /tmp/urace-node-c
./target/debug/urace \
  --state-dir /tmp/urace-node-c \
  --listen 127.0.0.1:7003 \
  --bootstrap 127.0.0.1:7001 \
  --node-name node-c
```

Each node has its own ledger, identity, and state. They discover each other via the bootstrap address and form a small P2P network — entirely on your local machine.

---

## Step 6: Generate an initial ledger

A fresh node starts with an empty ledger. To create a meaningful starting state:

```bash
./target/debug/urace init \
  --state-dir /tmp/urace-node-a \
  --product-name "my-test-product" \
  --intent "Build a reliable data extraction tool"
```

This creates:
- A node identity (Ed25519 keypair)
- A product record with your stated Intent
- An empty but initialized ledger
- An initial authority configuration

---

## Step 7: View the network state

When running multiple nodes, you can query their state:

```bash
# View node A's known peers
sqlite3 /tmp/urace-node-a/state.db "SELECT * FROM known_peers;"

# View capabilities published to the network
sqlite3 /tmp/urace-node-a/state.db "SELECT * FROM capabilities;"

# View the full ledger audit trail
sqlite3 /tmp/urace-node-a/state.db "SELECT * FROM ledger_entries ORDER BY sequence_number;"
```

---

## What to explore

| Experiment | What you'll learn |
|-----------|------------------|
| Submit work on node A, check if node B sees it | How P2P gossip propagates state |
| Accept work and check the ledger entry | What acceptance looks like in the record |
| Reject work and confirm no credit was issued | The acceptance gate working |
| Kill node A and restart it | Warm-start: how nodes recover state |
| Check the routing table after nodes connect | How Kademlia DHT peer discovery works |
| Run a WASM module through the executor | The sandboxed execution path |

---

## Contributing

See [`CONTRIBUTING.md`](../CONTRIBUTING.md) for the crate ownership table, invariant list, and commit discipline. Key invariants every contributor must know:

- **§62z** — Never document a feature without implementing it. Never add a doc section for a flag or behavior that does not exist in the code.
- **Authority boundary** — All execution paths go through `urace-authority`. Never route around `resolve()`.
- **Mint gate** — `score_delta > 0` is enforced before any UCR token mint.
- **Single source of truth** — Every cross-cutting constant lives in its authoritative crate. Never duplicate a protocol constant.

---

← [Economics](03_economics.md)
