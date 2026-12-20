# URACE — Build quality. Earn from every use.

← [README](../README.md) · [Collaborator Guide →](01_collaborator-guide.md)

---

## Two things URACE does simultaneously

**For product owners:** your software improves continuously — AI agents propose, build, and verify changes, all under your rules, without you initiating each step.

**For collaborators:** every accepted contribution to the network earns revenue permanently — from every borrow of what you built, every route you relay, every participant you introduce. Quality and adoption determine how much. There is no ceiling.

The same system does both. The product owner's demand for quality is exactly what creates the earning opportunity for contributors.

---

## Who earns in URACE

| Role | What you bring | What you earn |
|------|---------------|---------------|
| **Contributor** | Software features | 94% of borrow revenue × your equity share — forever |
| **Investor** | Capital (USDC) | Floor APY (10% genesis / 5% standard) + market upside |
| **Relay node** | Routing infrastructure | 3% of borrow fee per route (÷ hops) + per-epoch subsidy |
| **Peer introducer** | New participants | 1% of each introduced peer's first borrow fee |

**Build quality. Earn from every use — proportional to the quality of what you built and the adoption it attracts.**

A contribution that earns equity today keeps generating revenue as long as the network runs. Higher quality improvement → more equity → more earnings per borrow. More adoption → more borrows → more earnings. There is no expiry, no ceiling, no central gatekeeper deciding who gets paid.

---

## The simplest way to understand it

Imagine a marketplace where software capabilities are listed and borrowed:

- A contributor builds "extract structured data from PDFs" and lists it on the network
- Any node that needs that capability borrows it for a fraction of what it would cost to call an AI directly
- Every borrow pays the contributor automatically
- The contributor never does the work again — but earns from every use, forever

URACE is that marketplace, plus the governance layer that makes it trustworthy. The contributor cannot credit themselves. An independent acceptance gate verifies every contribution before it earns equity. Quality is measured, not declared — so borrowers can trust what they pay for, and contributors earn in proportion to what they actually delivered.

---

## How it works

URACE runs a continuous loop:

```
You define Intent (what you want the product to become)
            ↓
URACE plans work
            ↓
AI executor does the work (Claude Code, OpenHands, Codex, etc.)
            ↓
Evidence is collected (tests, diffs, traces)
            ↓
Acceptance gate verifies the result
            ↓
Accepted? → Product updated · contributor earns equity · fee split to all roles
Rejected? → Nothing changes · no credit issued
            ↓
Loop repeats
```

Nothing in this loop can be skipped. An AI cannot accept its own work. A contributor cannot credit themselves. A result cannot advance the product without passing verification. This is enforced architecturally — not by convention.

---

## The five layers

### 1. Intent — your direction
You define what you want the product to become. Not a task list — a direction. "I want this product to become a reliable data extraction tool for small businesses." Everything the system does must align with this. No AI can change your Intent without your explicit authority.

### 2. Authority — your rules
Before any action, the system checks: who authorized this, and do they have permission? AI agents operate inside a bounded permission grant. Permissions can only get narrower as they pass down — never wider. No agent can expand its own scope.

### 3. Execution — AI does the work
The executor receives explicit boundaries: what files it can touch, what it's trying to accomplish, what evidence it must provide. It works in a sandbox. When done, it returns a result — but cannot decide that result is accepted.

### 4. Acceptance gate — independent verification
Tests pass. Quality score meets the threshold. Intent alignment confirmed. Only then does work get accepted and merged. A rejected result leaves no trace on the product and earns nothing.

### 5. Economic attribution — everyone gets paid
When a borrow happens, the fee splits automatically:

```
  2% → Protocol reserve   (funds investor floor guarantee)
  3% → Relay node(s)      (÷ number of hops)
  1% → Peer introducer    (one-time per introduced peer)
 94% → Contributors       (by equity share)
```

Earnings settle in **USDC on Base** (1 UCR base unit = 1 microUSDC = $0.000001). No exchange required — earnings are stable and spendable immediately.

---

## Single node and P2P: earning alone vs earning together

### Single node
You run URACE on your own machine. Your AI agent improves your product. Your ledger records contributions. You earn credits for your own work. Full governance and acceptance gate apply.

**Is this valuable alone?** Yes — see [Single-Node Value](02_single-node.md).

### P2P network — where the multiplier kicks in
When nodes connect, every capability on the network becomes available to every other node:

- **You built it once. The whole network borrows it.** Every node that needs your capability pays you — not just your own node.
- **You run routing infrastructure. Every relayed request pays you.** You earn from traffic you route, not just features you built.
- **You introduced a new participant. Their first borrow pays you.** Network growth has direct economic value for the people who drive it.

The network grows organically from standalone value. Each node that connects amplifies the earning potential of every node already there.

---

## The semantic composition engine

The system maintains a live map of capabilities across the network — what exists, what's missing, and where gaps between capabilities could be filled. When a gap is detected (Capability A produces X, Capability C needs Y, nothing transforms X→Y), the system can commission an AI to build that bridge, verify it, and publish it.

**What this means for contributors:** every primitive you publish becomes a building block. When other nodes build on your primitive, you earn from every borrow of everything built on top of it — not just direct borrows of your original feature. The deeper a capability appears in the composition graph, the more earning opportunities flow up to its primitives.

---

## What URACE is NOT

| It is NOT | Why not |
|-----------|---------|
| An AI agent | It governs agents. It doesn't do the work itself. |
| A coding tool | It manages a product's economic lifecycle. Tools are one input. |
| A blockchain | It has an internal ledger and settles on chains, but it's not a chain. |
| A workflow engine | Workflows run tasks. URACE governs the meaning and economic value of outcomes. |
| A CI/CD pipeline | CI/CD runs your tests. URACE decides what should be built, verifies it, and attributes credit. |
| An agent orchestrator | Orchestrators schedule tasks. URACE enforces authority, acceptance, and economic accountability. |

---

## What "autonomous" means

Autonomous in URACE means **the system continues working without you initiating each step.** It does not mean the system operates without constraints. Every autonomous action is bounded by your Intent and your authority rules. The system evolves the product within your governance framework — not outside it.

---

← [README](../README.md) · [Collaborator Guide →](01_collaborator-guide.md)
