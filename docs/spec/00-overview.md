# URACE Protocol Specification — DRAFT

Status: DRAFT (Phase 1 of the Phase sequencing plan). Finalization in Phase 11 (CSL 1.0).

## Scope

This specification defines the normative behavior of the URACE protocol. It does not define the reference implementation shape — that is covered by the Rust workspace under `core/crates/` (future `/impl/crates/`). A conformance suite (`/conformance/`) tests any implementation against the clauses below.

## Primitives

URACE is a governance-first, P2P feature-exchange protocol with five primitives:

1. **mint** — a contributor publishes a verified software improvement; the network mints UCR as acceptance reward.
2. **list** — a listed feature becomes borrowable on the P2P exchange.
3. **borrow** — a borrower pays UCR to replay the cached outcome of a prior mint.
4. **relay** — relay peers route borrow traffic; each hop earns 3% / N of the borrow fee.
5. **govern** — governance updates signer sets, upgrades, custody signer sets, and emergency breakers under bicameral approval.

Every protocol action threads through:

- **Intake** (Phase 0d): freeform natural-language prompt → deterministic `GoalSpec` → `Intent`.
- **Authority** (`urace-authority::resolve`): single PDP; every PEP is a trust boundary.
- **Exchange composition**: composed capability authority ⊆ ⋃ fragment authorities (plus Bridge authority-intersection, Rule A).
- **Economics**: `score_delta > 0` before every mint; burn-on-redemption on every UCR → USDC redemption.
- **Settlement rails**: EVM / USDC primary (1 UCR = 1 µUSDC); Lightning for bulk ≥ `lightning_bulk_threshold_units` (default 10⁸).
- **Audit journal**: HMAC-chained; byte-identical replay from genesis.

## Normative files

- [`01-intake.md`](01-intake.md) — freeform prompt → authority-gated Intent.
- [`02-authority.md`](02-authority.md) — PDP, PEP, reserved phrases, delegation attenuation, fleet policy.
- [`03-exchange.md`](03-exchange.md) — feature catalog, fragment composition, Bridge, EnvelopeStore.
- [`04-economics.md`](04-economics.md) — UNIT, bootstrap subsidy, vesting, redemption tranches, burn-on-redemption.
- [`05-governance.md`](05-governance.md) — emergency dispatch, custody governance, bicameral upgrade, breakers.
- [`06-p2p-settlement.md`](06-p2p-settlement.md) — DHT, sybil collateral, relay fee, settlement rails, custody reconciliation.
- [`07-wire.md`](07-wire.md) — wire schemas; executor ABI moves to `wire/executor.proto` in Phase 4.
- [`08-conformance.md`](08-conformance.md) — conformance clause index; how an implementation proves compliance.

## Terminology

Throughout: **MUST**, **MUST NOT**, **SHALL**, **SHOULD**, **MAY** follow [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119) usage.

- **UNIT** — 10⁸; a single UCR = 10⁸ micro-units.
- **Epoch** — Bitcoin-anchored discrete time step; dead-man force-advance at `max_wall_seconds_per_epoch` (default 14 400 s). Counters never regress.
- **E0..E5** — evidence grades; E0 claims score 0.0 after discount; no E0 claim satisfies an E3+ gate.
- **AuthorityDecision** — the single output of `urace-authority::resolve`; every PEP enforces on this decision.
- **IntentAnchor** — threshold-signed scope binding per plan; carries `permitted_scope: BTreeSet<CapabilityId>` and `signature`.
- **SizeClass** — monotonic feature-size classifier; locks at purchase (`size_class_at_purchase`); promotion applies to future mints only.

## Invariant index (summary)

A full invariant list is distributed across crate-local `CLAUDE.md` files. The normative subset surfaced here is:

1. **Authority boundary** — all execution routes through `urace-authority::resolve` / `AuthorizationPipeline`. Reserved phrases `override authority`, `bypass authority`, `ignore authority` hard-reject.
2. **Delegation attenuation** — `child ⊆ parent`.
3. **Composition authority** — composed authority ⊆ ⋃ fragment authorities.
4. **Mint gate** — `score_delta > 0`.
5. **Evidence grade** — no E0 claim satisfies E3+.
6. **UNIT = 10⁸** — no alternate scale.
7. **Burn-on-redemption** — every UCR → USDC pairs with a `BurnOnRedemptionLedger::burn` plus `TokenLedger::total_supply` decrement.
8. **Relay fee** — 3% / N per hop via `RelayPath::hop_payouts()`.
9. **Rail hierarchy** — EVM / USDC primary; Lightning bulk-only ≥ `PegConfig.lightning_bulk_threshold_units`.
10. **Cold reserve immutability** — `UraceColdReserve.sol` principal flow immutable; views upgradable via `UraceColdReserveViewProxy`; USDC-only.
11. **Epoch monotonicity** — counters never regress.
12. **Two-phase upgrade** — launcher validates candidate before activation; exit 75 re-validate; exit 76 one retry.
13. **Bicameral upgrade** — governance approval + equity ratification for `EconomicsTouching` / `Constitutional`; `SecurityHotfix` bypasses governance only.
14. **FairQuote 17-axis parity** — every borrow quote qualified by a `FairQuote` whose 17 axes compose into deterministic integer-bps price in `[base/2, base×2]`; no `f64` on the quote path. Owner: `urace-exchange/src/fair_quote.rs` (clause 4.20).
15. **Borrow quality + savings guarantee** — for every quote, `urace_borrow_quality(set) >= executor_direct_quality` **AND** `urace_borrow_cost(set) < executor_direct_cost`. The market **MUST** never return a strictly-worse alternative to calling the executor directly. Owner: `urace-exchange/src/borrow_quality_gate.rs` (clause 4.21).

## Version

- Spec draft: `urace-spec-draft-0.1.0` (Phase 1).
- Target finalized: `CSL-1.0` (Phase 11).
