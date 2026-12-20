# How URACE Works

← [What URACE Is](00_what-is-urace.md) · [Economics →](03_economics.md)

---

## The continuous loop

URACE runs a loop, forever:

```
You define Intent
       ↓
URACE plans work
       ↓
AI executor does the work
       ↓
Evidence is collected
       ↓
Work is validated against criteria
       ↓
Accepted? → Contributor credited, product updated
Rejected? → Nothing changes, no credit issued
       ↓
Loop repeats
```

Nothing in this loop can be skipped. An AI cannot accept its own work. A contributor cannot credit themselves. A result cannot advance the product without passing validation. This is enforced at every step — not by convention, but by the system's architecture.

---

## The five layers, explained simply

### 1. Intent (your direction)
You define what you want the product to become. This is not a task list — it's a normative direction. "I want this product to become a reliable data extraction tool for small businesses." Everything the system does must align with this. AI cannot change your Intent without your authority.

### 2. Authority (your rules)
Before any action happens, the system checks: *who authorized this, and do they have permission?* An AI agent gets a bounded permission grant: "you may read and modify files in this workspace, run tests, and nothing else." The agent cannot expand its own permissions. This is called authority attenuation — permissions can only get narrower as they pass down, never wider.

### 3. Execution (AI does the work)
The executor (an AI agent) receives a work request with explicit boundaries: what files it can touch, what it's trying to accomplish, what evidence it must provide, how long it has. It works inside a sandbox. When it's done, it returns a result — but it cannot decide that result is accepted.

### 4. Acceptance gate (independent verification)
The result is verified: do tests pass? Does it align with Intent? Does the quality score meet the threshold? Only if all criteria are met does the work get accepted and merged into the product's authoritative state. A rejected result leaves no trace on the product.

### 5. Economic attribution
When work is accepted, the contributor (the peer who ran the executor, or the peer who relayed the work) earns a credit in the internal ledger. This credit is proportional to the quality improvement the work produced. Settlement to real money (Lightning, stablecoins) happens separately and optionally.

---

## Single node vs. P2P network

### Single node (you, alone)

You run URACE on your own machine. Everything happens locally:
- Your AI agent runs in your sandbox
- Your ledger records your contributions
- You accept or reject work yourself (or via automated criteria)
- You earn credits for your own work

**Is this valuable alone?** Yes, significantly. See [Single-Node Value](02_single-node.md).

### P2P network (multiple nodes)

Multiple independently operated nodes join a shared network:
- Node A has a capability that Node B needs → Node B borrows it (and pays a small fee)
- Node C does work that benefits Node D's product → Node C earns a relay credit
- Nodes agree on shared economic state without a central server
- Each node keeps its own authoritative ledger; shared facts are reconciled via protocol

The network grows organically from standalone value. If single-node is useful, nodes naturally want to connect to amplify that value.

---

## How the pieces connect

```
Your Intent
     │
     ▼
Authority Check ──────────────── blocks everything unauthorized
     │
     ▼
Work Planner ─────────────────── breaks Intent into executable tasks
     │
     ▼
Executor Router ─────────────── picks the right AI for the job
     │
     ├── Claude Code
     ├── OpenHands
     ├── Codex
     └── (any A2A-compatible agent)
     │
     ▼
Evidence Collector ──────────── gathers proof: test results, diffs, traces
     │
     ▼
Acceptance Gate ─────────────── validates against criteria, blocks bad work
     │
     ├── Pass → Product updated, contributor credited
     └── Fail → Nothing changes, no credit
     │
     ▼
Ledger ──────────────────────── permanent, signed, auditable record
     │
     ▼
Economic Settlement ──────────── optional: Lightning / stablecoins
```

---

## The semantic composition engine

The system maintains a map of *capabilities* — things that can be accomplished. It knows what capabilities exist, what's missing, and when a gap exists between two capabilities (A can do X, C needs Y, but nothing transforms X→Y). It can dispatch an AI executor to close that gap, validate the bridge, and publish it — not just execute pre-specified tasks.

---

## What "autonomous" actually means

Autonomous in URACE means: **the system continues working without you initiating each step.** It does not mean the system operates without constraints. Every autonomous action is bounded by your Intent and your authority rules. The system evolves the product within your governance framework, not outside it.

---

← [What URACE Is](00_what-is-urace.md) · [How the Economics Work →](03_economics.md)
