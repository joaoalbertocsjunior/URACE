# How the Economics Work

← [How It Works](01_how-it-works.md) · [Getting Started →](04_getting-started.md)

---

## The core idea

URACE does not pay people for doing work. It pays people for **accepted, verified improvements** to a product.

This distinction matters enormously. An AI can generate a thousand lines of code. Only the lines that pass acceptance, improve quality, and align with Intent generate economic value. The rest are simply discarded.

---

## The internal ledger (UCR units)

URACE uses an internal accounting unit called UCR (you can think of it as "contribution credit"). One UCR unit = 1/100,000,000 — it's a fixed-point number, like how Bitcoin has satoshis.

**UCR is not a cryptocurrency.** It's an internal accounting entry. Like points on a loyalty card — meaningful within the system, but not a tradeable token on any blockchain.

What UCR tracks:
- Who contributed what
- How much quality improvement that contribution produced (measured by an Acceptance Quality Score)
- What share of product value each contributor has earned

UCR is earned when:
1. Work is submitted
2. Work passes acceptance (quality score above threshold)
3. The quality improvement delta is calculated
4. That delta × a base reward = UCR credited to the contributor

UCR is NOT earned when work is rejected, when quality doesn't improve, or when submission lacks proper authorization.

---

## The quality score (APS)

The Acceptance Quality Score measures whether a contribution actually improved the product — not just whether it was accepted. This prevents "accept everything to earn more" gaming.

A higher quality improvement → more UCR. A trivial change → minimal UCR. A regression → no UCR, and potentially a penalty to reputation.

The score is decomposed into four dimensions with fixed weights:

| Dimension | Weight | What it measures |
|-----------|--------|-----------------|
| Correctness | 40% | Tests pass, behavior matches spec |
| Security | 30% | No new vulnerabilities, no downgraded permissions |
| Performance | 15% | No regressions in latency or throughput |
| Maintainability | 15% | Code readability, complexity, test coverage |

A contribution must pass the composite threshold. Weights are configurable but must sum to 1.0.

**Score decay:** quality scores erode each epoch (default 2% per epoch) so stale features do not permanently block better newcomers. Each adoption event adds a 0.05 boost. The decay floor is 0.0.

**Replacement challenges:** a newer feature can formally challenge an incumbent. If the challenger leads for a configured number of consecutive epochs, the incumbent is eligible for deprecation.

---

## Separation of duties (the fraud prevention layer)

URACE enforces that:
- **A contributor cannot verify their own work.** The person (or agent) who does the work is not the one who decides if it's good.
- **A verifier cannot credit themselves.** The person who approves work doesn't get the credit for it.
- **Settlement requires independent confirmation.** A single party cannot unilaterally move funds.

This isn't a policy — it's enforced by the system architecture. No configuration can disable it.

---

## From internal credits to real money

UCR credits are entitlements — they represent a right to settlement, not money itself.

Settlement is optional and happens through external adapters:

| Rail | How it works |
|------|-------------|
| **Lightning Network** | Instant, low-fee Bitcoin payments via BOLT11 invoices |
| **EVM stablecoins** | ERC-20 token transfers on Ethereum-compatible chains via the `alloy-rs` adapter (`evm-alloy` feature in `urace-settlement`) |
| **Bank payments** | Via payment provider integration (future) |

**Key insight:** URACE does not mint cryptocurrency. It issues entitlements and coordinates settlement using assets that already exist. This avoids regulatory complexity and dependency on any single blockchain.

**Who actually pays contributors?** Borrowers do — directly. When a peer borrows a capability, the borrow fee is split proportionally among the equity holders of that capability (the contributors who built it). There is no central pool intermediary. No borrowers means no revenue; more adoption means more earnings.

Borrowers also face a market floor: declared borrow prices cannot fall below 90% of the market clearing price, preventing deflation gaming. Access to restricted-tier capabilities requires paying the tier's higher rate.

The flow:
```
Borrower pays borrow fee
        ↓
Fee split proportionally across capability equity holders
        ↓
UCR entitlement created per contributor (internal ledger)
        ↓
Funding source verified
        ↓
Settlement instruction generated
        ↓
Payment made via Lightning or stablecoin
        ↓
Settlement receipt recorded in ledger
```

---

## Economic incentives in the network

Beyond direct contribution rewards, URACE has two additional incentive mechanisms:

### Relay incentive
When Peer A relays a work request to Peer B (because Peer B has the right capability), and Peer B successfully completes it, Peer A earns **3% of the task reward** as a relay fee. This incentivizes efficient routing and capability sharing.

### Bootstrap reward
When a node introduces a new peer to the network, the introducing node earns **1% of the new peer's first task reward** (a one-time reward). This incentivizes network growth.

### Borrow cost ceiling
A borrow costs at most **1% of the cheapest qualified executor's direct price** for the same capability. If the cheapest executor lowers their price, the borrow ceiling drops automatically. This guarantees borrowing is always dramatically cheaper than calling an executor directly.

### Compositional discount
When a feature is composed from primitives already on the network, the composed borrow price is the sum of primitive prices discounted by **0.90 per composition depth level**. Primitives earn revenue from every downstream borrow of features that build on them. Depth-1 compositions pay full price; deeper compositions pay progressively less, floored at the primitive ceiling.

### Automatic supply cap
The maximum issuable UCR is `pool_balance / (peg_rate × reserve_ratio)`. As borrow fees flow into the pool the cap rises automatically. The only governance-controlled parameter is `reserve_ratio` (default 110%), which requires a timelock before it can change.

---

## The double-entry ledger

Every economic event in URACE follows double-entry accounting (the same principle used in all financial accounting since the 1400s):
- Every credit has a corresponding debit
- The ledger always balances
- No value appears from nowhere

This makes the economic record auditable, reconcilable, and resistant to manipulation.

---

## What "on-chain" means in URACE

URACE does not live on a blockchain. But it can interact with blockchains:

- **Settlement:** When a contributor wants to be paid in Lightning BTC or stablecoins, URACE generates a settlement instruction that is executed via the appropriate adapter
- **Attestation:** Provenance records (who built what, when, with what evidence) can be anchored to public chains for independent verification
- **Cross-federation:** Future versions can allow independently operated URACE networks to verify each other's authority chains using on-chain anchors

The blockchain is a settlement and verification rail, not the core system.

---

## What to watch out for

| Risk | How URACE handles it |
|------|---------------------|
| Wash trading (fake contributions) | Ring composition detection, wash-trade amount floor, rate limits |
| Self-crediting | Separation of duties enforced architecturally |
| Duplicate claims | Content-digest deduplication before credit |
| Economic fraud | Double-entry ledger; every transaction reconcilable |
| Unfunded entitlements | Funding source verified before settlement instruction generated |

---

← [How It Works](01_how-it-works.md) · [Getting Started →](04_getting-started.md)
