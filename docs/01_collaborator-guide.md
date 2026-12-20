# URACE — What You Earn, What You Risk, Why It Works

← [What URACE Is](00_what-is-urace.md) · [Single Node →](02_single-node.md)

---

## Who this is for

URACE has four roles. Every role earns. This document explains what each role earns, under what conditions, and what realistic outcomes look like.

| Role                | What you bring           | What you earn                               |
| ------------------- | ------------------------ | ------------------------------------------- |
| **Investor**        | Capital (USDC or BTC)    | Guaranteed floor APY + market upside        |
| **Contributor**     | Software features        | Revenue from every borrow of what you built |
| **Relay node**      | Infrastructure (routing) | Per-hop fee on every task you route         |
| **Peer introducer** | New participants         | Cut of every borrow by peers you brought in |
|                     |                          |                                             |

---

## Investors

You deposit capital into the URACE pool. The pool backs UCR issuance and earns a share of every borrow fee that flows through the network. You earn without building anything.

### What you get

- **Guaranteed floor APY** on your principal — permanent, not time-limited.
  - Genesis round investors: **10% per year**
  - Standard round investors: **5% per year**
- **Pool growth upside**: as the network grows, the pool grows. When you exit, you receive the market value of your stake — not just your original capital. If the pool doubled, your redemption value doubled too.
- **Principal protection**: the pool must remain solvent for redemptions. You cannot withdraw if doing so would breach the solvency buffer — this protects remaining investors, not just you.

### Genesis vs standard

| Round | Floor APY | Why it's better | When |
|-------|-----------|----------------|------|
| Genesis | 10% | You fund the network before it has users — higher reward for higher risk | Before epoch 0 |
| Standard | 5% | You join after the network has demonstrated demand | Any time after genesis |

### How the floor guarantee is paid

The protocol routes 2% of every borrow fee into a reserve. When you claim your floor yield, it's paid from that reserve. If the reserve runs short, the protocol records the deficit as debt and pays it when volume recovers — the obligation never disappears, it just defers.

### What could go wrong

The floor is guaranteed as long as the pool remains solvent. A catastrophic adoption failure (zero borrow volume, sustained) could eventually exhaust the pool. This is the fundamental risk — it is a capital allocation in a network that must achieve adoption to sustain returns.

### Realistic investor returns

| Scenario | Invested | Floor guarantee (1 yr) | High-adoption upside |
|----------|----------|------------------------|---------------------|
| Genesis, $10K | $10,000 | $1,000 | $5,000–$50,000+ |
| Standard, $10K | $10,000 | $500 | $1,000–$20,000+ |
| Genesis, $100K | $100,000 | $10,000 | $50,000–$500,000+ |

---

## Contributors

You build software features. Every time another participant borrows that feature, you earn a cut — forever. You don't need capital. You earn from what you built.

### What you get

- **94% of every borrow fee** goes to contributors, split by equity share
- If you are the sole contributor to a feature, you get all 94%
- If you co-contributed, you share proportionally to your equity
- **Features you build today earn revenue years from now** — there is no expiry

### Quality determines how much you earn

Your equity share is proportional to your quality improvement at contribution time. A contribution that moves the quality score by 0.8 earns 4× more equity than one that moves it by 0.2. This is not arbitrary — it reflects what borrowers are actually paying for: quality they can rely on.

**Score decay** ensures quality is maintained: each epoch, a feature's score erodes slightly. Each borrow event partially restores it. Features that stop attracting borrowers slowly lose ground to better alternatives — which is correct behavior.

### How much can you earn?

| Scenario | Daily borrows | Borrow price | Annual earnings |
|----------|--------------|-------------|----------------|
| Popular feature, sole owner | 100 | $0.10 | ~$3,431 |
| Niche feature, sole owner | 10 | $0.05 | ~$172 |
| Primitive used by 5 composed features | 100 total | $0.05 | ~$1,716 |

The borrow price ceiling is 1% of the cheapest qualified executor's direct cost for the same capability:

| Executor | Direct cost (1M tokens) | Borrow ceiling |
|----------|------------------------|----------------|
| GPT-4o | $25.00 | $0.25 |
| Claude Sonnet | $15.00 | $0.15 |
| Claude Haiku | $1.25 | $0.013 |
| Gemini 1.5 Pro | $7.00 | $0.07 |

Composed features cost even less: each composition depth level applies a 0.90× discount, so primitives that become building blocks for other features cost their borrowers progressively less.

---

## Relay nodes

You run routing infrastructure. Every task that travels through your node earns you a fee — no building required, just keeping your node online and well-connected.

### What you get

- **3%/N of every borrow fee** you relay, where N is the number of hops in the route
- Single-hop route: you get the full 3%
- Three-hop route: you and two other relay nodes each get 1%
- This design is sybil-resistant: adding fake hops to a route reduces your share, not increases it
- **Flat per-epoch subsidy** during the bootstrap period: relay infrastructure operators receive a fixed payment each epoch from the genesis pool, independent of route volume — running early infrastructure is compensated

### How much can you earn?

| Scenario | Tasks/day | Avg borrow fee | Annual relay earnings |
|----------|-----------|---------------|----------------------|
| 500 tasks/day, single-hop | 500 | $0.05 | ~$548 |
| 1000 tasks/day, single-hop | 1,000 | $0.05 | ~$1,095 |
| 500 tasks/day + bootstrap subsidy | 500 | $0.05 | ~$548 + subsidy |

Relay nodes are paid before contributors from the borrow fee — your 3% comes off the top, so your earnings don't depend on how many contributors share the remaining 94%.

---

## Peer introducers

You grow the network by bringing in new participants. Every time a participant you introduced borrows a capability for the first time, you earn a cut.

### What you get

- **1% of the first borrow fee** from every participant you introduced
- One-time per introduced peer
- No ongoing obligation — your earn is captured at their first transaction

This is funded directly from borrow fees, not from the genesis pool. It runs for as long as the network runs — there is no expiry on introduction rewards.

---

## Cold-start: earning before the network has users

The bootstrap period solves the cold-start problem: how do early contributors earn before borrow volume exists? The genesis pool (funded by founding investors) pays subsidies directly from capital reserves.

### How the bootstrap subsidy works

- The subsidy rate is proportional to the genesis pool size — larger investment = more generous early rewards
- **Early movers earn up to 3× more** — the multiplier starts at 3× and decays as the pool is consumed. Going first is rewarded most.
- **Quality-proportional**: a higher quality improvement earns a larger subsidy. Submitting noise earns nothing.
- **Maximum 3 submissions per participant per epoch** — prevents flooding with low-effort contributions

### When does bootstrap end?

The bootstrap period ends on the first of three conditions:

1. **Adoption reached**: borrow volume hits the threshold — the network is self-sustaining, subsidies are no longer needed
2. **Pool depleted**: the per-contribution subsidy drops below a meaningful threshold — the pool has been naturally distributed
3. **Safety ceiling**: a governance-set maximum of 2000 epochs (≈ 2000 hours) — no matter what, bootstrap does not last forever

After bootstrap, all earnings come from market activity only.

---

## How earnings settle: USDC primary, Lightning for bulk

Earnings settle primarily in **USDC**:
- 1 UCR base unit = 1 microUSDC ($0.000001)
- Features cost micro-amounts ($0.001–$0.25) — USDC handles these cleanly with no price volatility
- No exchange required; earnings are stable and spendable immediately

**Lightning BTC** is dormant. The rail exists in the codebase but is not compiled by default.
Re-enabling requires recompiling with `--features lightning` AND a governance proposal demonstrating
demonstrated borrow-volume demand. USDC on Base is the only active settlement rail.

The UCR/USDC peg rate is governance-voted before mainnet and changes only via timelock proposal (minimum 72 epoch notice). Once set, it is stable.

---

## The full fee split, every borrow

```
Every borrow fee →
  2%  → Protocol reserve  (funds investor floor guarantee)
  3%  → Relay node(s)     (÷ N hops in multi-hop routes)
  1%  → Peer introducer   (one-time, at first borrow)
 94%  → Contributors      (split by equity share)
────
100%
```

---

## What guarantees and what doesn't

| Item | Guaranteed? | Condition |
|------|-------------|-----------|
| Investor floor APY | Yes (accrues as debt if reserve short) | Pool remains solvent |
| Investor principal | Yes (redemption gate) | Pool above solvency buffer |
| Investor market upside | Yes (automatic) | Pool grows with adoption |
| Contributor earnings | Proportional to borrows | Network has adoption |
| Relay earnings | Proportional to routed volume | Network has adoption |
| Bootstrap subsidy | Yes, until end condition | Within bootstrap period |
| Peg rate stability | Yes (72-epoch timelock) | Always |

No protocol guarantees earnings on zero activity. URACE guarantees fairness: everyone earns exactly what their capital and contribution justify, with downside protection for committed capital and no gatekeepers on the upside.

---

← [What URACE Is](00_what-is-urace.md) · [Single Node →](02_single-node.md)
