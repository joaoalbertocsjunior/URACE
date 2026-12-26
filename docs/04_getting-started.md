# Getting Started: Build, Run, and Explore

← [Economics](03_economics.md) · [Glossary →](05_glossary.md)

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

## Optional: Install recommended helper tools

URACE runs standalone. Three helper tools make day-to-day work faster and
are fully optional:

- **serena** — symbol-first code navigation (installed via `uvx`)
- **ast-grep** — bulk pattern refactor (installed via `cargo`)
- **caveman** — terse-voice helper (installed via `uvx`)

Pick whichever path fits your shell. Each is best-effort: a failure in the
batch run never blocks URACE.

### Linux / macOS / WSL

```bash
# Full recommended set
./scripts/install-recommended.sh

# Or just one tool
./scripts/install-recommended.sh --serena-only
./scripts/install-recommended.sh --ast-grep-only
./scripts/install-recommended.sh --caveman-only
```

### Windows (PowerShell)

```powershell
# Full recommended set
.\scripts\install-recommended.ps1

# Or just one tool
.\scripts\install-recommended.ps1 -SerenaOnly
.\scripts\install-recommended.ps1 -AstGrepOnly
.\scripts\install-recommended.ps1 -CavemanOnly
```

### Via the `urace` binary (any OS, after Step 1)

```bash
./target/debug/urace install --recommended
./target/debug/urace install --with serena --with ast-grep
```

Prerequisites: `uv` (for serena/caveman) and `cargo` (for ast-grep). The
scripts print the install URL if a prerequisite is missing and continue
with the remaining tools.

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

## Step 4: Inspect the state

URACE stores state as JSON and JSON Lines files under `~/.urace/state/`. You can read them directly:

```bash
# Main runtime state
cat ~/.urace/state/state.json | jq .

# UCR credit ledger (one JSON record per line)
cat ~/.urace/state/credit_ledger.jsonl

# Goals / intent history
cat ~/.urace/state/goals.jsonl
```

HMAC signatures in each record protect integrity but do not encrypt content — everything is human-readable.

---

## Step 5: Connect to the network

To join or test the P2P network, start a local bootstrap node and add peers:

```bash
# Start a local discovery-only bootstrap node (foreground, Ctrl-C to stop)
./target/debug/urace network bootstrap-node start --port 9090

# In another terminal: add a known peer (address printed by the bootstrap node)
./target/debug/urace network bootstrap <peer_id@host:port>

# Check connected peers
./target/debug/urace network peers

# Check P2P status
./target/debug/urace network status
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

← [Economics](03_economics.md) · [Glossary →](05_glossary.md)
