# How the Economics Work

← [Single Node](02_single-node.md) · [Getting Started →](04_getting-started.md)

---

> **Scope note.** This document describes the UCR internal accounting unit
> and Paid Mode code shipped in the URACE reference implementation. UCR
> issuance, contract signing, key custody, mainnet deployment, settlement
> rails, and pool operation are operator-run and are not a deliverable of
> any LFDT Lab proposal. UCR is not issued, hosted, operated, or endorsed
> by the Linux Foundation or LFDT.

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

Settlement happens through external adapters. **EVM stablecoins (USDC) are the preferred rail**: 1 UCR base unit = 1 microUSDC ($0.000001), giving UCR the micro-transaction resolution needed for small borrow fees and ensuring earnings are stable and spendable without exchange.

| Rail | How it works | When it's used |
|------|-------------|---------------|
| **USDC on Base** | USDC on Ethereum L2 (Base) | Active — all settlement |
| **Bank payments** | Via payment provider integration | Future |

**Key insight:** URACE does not mint cryptocurrency. It issues entitlements and coordinates settlement using assets that already exist. This avoids regulatory complexity and dependency on any single blockchain.

**Who actually pays contributors?** Borrowers do — directly. When a peer borrows a capability, the borrow fee is split proportionally among the equity holders of that capability (the contributors who built it). There is no central pool intermediary. No borrowers means no revenue; more adoption means more earnings.

The flow:
```
Borrower pays borrow fee
        ↓
Fee split: 2% reserve · 3% relay · 1% introducer · 94% contributors
        ↓
UCR entitlement created per contributor (internal ledger)
        ↓
Funding source verified
        ↓
Settlement instruction generated
        ↓
Payment made via USDC on Base
        ↓
Settlement receipt recorded in ledger
```

---

## Economic incentives in the network

### Contributors
Contributors earn **94% of every borrow fee**, split by equity share. Equity is proportional to quality improvement at contribution time. The same contribution earns forever — there is no expiry.

### Relay nodes
When a peer routes a borrow request through its node to reach a capable peer, it earns a relay fee. The total relay allocation is **3% of the borrow fee**, split evenly across all hops in the route:

- Single-hop route: the relay node gets 3%
- Three-hop route: each relay node gets 1%

**This design is self-policing**: a relay node cannot increase its own earnings by inserting extra hops — doing so only divides the pool further. Future cryptographic relay receipts (per-hop proofs of forwarding) will close any remaining audit gap.

**Bootstrap relay subsidy**: during the bootstrap period, relay infrastructure operators receive a flat per-epoch payment from the genesis pool, independent of route volume. Running early routing infrastructure is compensated.

### Peer introducers
When a peer introduces a new participant to the network, the introducing peer earns **1% of the new participant's first borrow fee**. One-time per introduced peer, funded directly from borrow fees.

### Borrow cost ceiling
A borrow costs at most **1% of the cheapest qualified executor's direct price** for the same capability. If the cheapest executor lowers their price, the ceiling drops automatically. Borrowing is always dramatically cheaper than calling an executor directly.

### Compositional discount
When a feature is composed from primitives already on the network, the composed borrow price is the sum of primitive prices discounted by **0.90 per composition depth level**. Primitives earn revenue from every downstream borrow of features that build on them.

### Automatic supply cap
The maximum issuable UCR is `pool_balance / (peg_rate × reserve_ratio)`. As borrow fees flow into the pool, the cap rises automatically. The only governance-controlled parameter is `reserve_ratio` (default 110%), which requires a timelock before it can change.

---

## The pool — how funders earn

Network investors deposit capital into the URACE pool. The pool backs UCR issuance and earns from every borrow fee (via the 2% protocol reserve). Investors earn:

- **Floor APY** on invested principal: 10% for genesis investors, 5% for standard investors — permanent, not time-limited
- **Market upside**: the pool grows as borrow volume grows. On redemption, investors receive the market value of their shares (shares × current pool price per share), floored at their original principal. Pool growth is passed through directly.

Redemption is gated by a solvency buffer — the pool must retain enough backing to stay solvent after any single redemption. If the protocol reserve cannot cover all simultaneous floor claims, the deficit accrues as protocol debt and is paid when volume recovers.

---

## Capital protections

Five mechanisms protect the pool from stress events and align incentives over time.

### Mint-side vesting
UCR minted through acceptance-reward paths vests linearly over a configurable number of epochs (default 72). Unvested UCR cannot be redeemed for USDC, but it is immediately usable for borrows and governance votes. This prevents a contributor from minting a large reward and immediately draining USDC from the pool — vesting spreads the redemption impact across months.

### Redemption queue with tranching
All redemption requests (investor share redemptions and UCR→USDC conversions) enter a single queue that advances one epoch at a time. The queue services claims in priority order: Genesis floor claims first, Standard floor claims second, contributor redemptions third (pro-rata). Each epoch has a per-epoch unit throughput cap. This prevents bank-run dynamics: a surge of simultaneous redemptions is spread over multiple epochs rather than collapsing the pool.

### Sub-pool separation
The reserve splits into three sub-pools:
- **Operations** — covers protocol operating costs (never touched by yield payouts)
- **Insurance** — covers unexpected floor-APY shortfalls after the Yield pool is exhausted
- **Yield** — the primary source for floor APY payouts

Yield payouts draw from Yield first, then Insurance. Operations is isolated from yield flow, so operational expenses never compete with investor floor obligations.

### Treasury breaker
A circuit breaker monitors the reserve ratio each epoch. If the ratio stays below a configurable floor for `N` consecutive epochs (default 3), the breaker trips and an `EmergencyProposal::FreezeMinting` is automatically dispatched under a reserved governance role. Minting resumes only after governance votes to close the breaker — subsidy drain during stress is capped by this automatic pause.

### Burn-on-redemption
Every UCR→USDC redemption burns the redeemed UCR and decrements the token supply atomically. Outstanding UCR and outstanding USDC obligations stay in lockstep — no phantom UCR survives after its USDC backing has been paid out.

---

## Cold-start: the bootstrap period

The bootstrap period solves the cold-start problem: how do early contributors earn before the network has borrow volume?

The genesis pool (funded by founding investors) pays subsidies directly. The subsidy rate is pool-relative:

- **Early movers earn up to 3× more** — the multiplier starts at 3× and decays as the pool is consumed
- **Quality-proportional** — a higher quality improvement earns a larger subsidy; submitting noise earns nothing
- **Anti-gaming** — maximum 3 contributions per participant per epoch; minimum quality threshold required

The bootstrap period ends on the first of three conditions:
1. Borrow volume reaches the adoption threshold (network is self-sustaining)
2. The subsidy rate drops below a meaningful floor (pool naturally distributed)
3. The governance-set safety ceiling of 2000 epochs is reached

After bootstrap, all earnings come from borrow fees only.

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

- **Settlement:** When a contributor wants to be paid, URACE generates a USDC settlement instruction executed via the Base adapter
- **Attestation:** Provenance records (who built what, when, with what evidence) can be anchored to public chains for independent verification
- **Cross-federation:** Future versions can allow independently operated URACE networks to verify each other's authority chains using on-chain anchors

The blockchain is a settlement and verification rail, not the core system.

---

← [Single Node](02_single-node.md) · [Getting Started →](04_getting-started.md)

---

## Custody architecture: Hybrid-D

URACE uses a split cold/hot reserve model called **Hybrid-D** to protect UCR backing while keeping the hot multisig operational for routine settlement.

### Key decisions (D1–D10)

| # | Decision | Rationale |
|---|----------|-----------|
| D1 | USDC on Base as sole settlement rail | Stable value, L2 fees, broad EVM availability |
| D2 | 80/20 cold/hot split | Minimises hot-wallet attack surface while maintaining operational liquidity |
| D3 | 24h timelock on cold→hot releases | Forces governance visibility before large USDC movements |
| D4 | Redemption queue with tranching | Prevents bank-run dynamics; genesis investors protected first |
| D5 | Mint-side vesting (72 epochs default) | Aligns contributor incentives; unvested UCR cannot be redeemed |
| D6 | Treasury breaker auto-trigger | Automatic FreezeMinting proposal prevents subsidy drain during stress |
| D7 | Sub-pool split (ops/insurance/yield) | Independent accounting for operational costs vs. yield guarantees |
| D8 | Burn-on-redemption | Supply tracks USDC obligations; no phantom UCR |
| D9 | Bitcoin block anchor for epochs | External, manipulation-resistant clock; dead-man fallback for liveness |
| D10 | Proof-of-reserves daily export | Public transparency without requiring on-chain attestation |

### Hot/cold split rationale

The cold reserve (`UraceColdReserve.sol`) holds ≥ 80 % of USDC backing and is non-upgradable for principal flows. Only the view periphery (`UraceColdReserveViewProxy`) is upgradable. The hot multisig (threshold-of-N) holds the remaining ≤ 20 % for settlement liquidity.

`CustodyReconciler` checks the actual cold fraction daily. When outside `[target − tolerance, target + tolerance]` (default `[0.75, 0.85]`), it schedules a rebalance via `scheduleReleaseToHot` (cold → hot, 24h timelock) or proposes a hot → cold deposit (immediate, no timelock needed).

### Contract tooling

Solidity contracts live under `core/contracts/`. The reference toolchain is [Foundry](https://book.getfoundry.sh/) (`forge`, `cast`, `anvil`). Contract tests are run with `forge test`; Rust integration tests exercise the deployed ABIs via `alloy`. Foundry is not required to run the Rust node — only to develop or audit the contracts.

### Stage roadmap

| Stage | Description | Status |
|-------|-------------|--------|
| Stage 1 | Hot multisig = governance multisig (same keys) | Implemented |
| Stage 2 | Separate hot and governance multisigs | Deferred |
| Stage 3 | On-chain proof-of-reserves oracle | Deferred |

### Catastrophe-defense table

| Threat | Defence |
|--------|---------|
| Hot wallet compromise | 80 % of USDC in cold reserve, unaffected |
| Cold contract bug | View proxy upgradable; principal flow immutable — no arbitrary sweep |
| Governance attack | vUCR weighted quorum + timelock on parameter changes |
| Bank run | Redemption queue with per-epoch cap; GenesisFloor protected first |
| Subsidy drain | Treasury breaker → automatic FreezeMinting |
| Epoch gridlock | Bitcoin anchor dead-man fallback (14 400 s max) |
