# docs/spec

## Role
Normative URACE protocol specification (DRAFT in Phase 1; finalized as CSL 1.0 in Phase 11).

## Entry points
- 00-overview.md — primitives, terminology, invariant index, version
- 01-intake.md — freeform-prompt intake pipeline (clauses 1.1–1.24)
- 02-authority.md — PDP / PEP, reserved phrases, delegation attenuation, intent anchor (Rule C)
- 03-exchange.md — composition, Bridge (Rule A), size_class (Rule E), envelope store
- 04-economics.md — UNIT, mint gate, vesting, redemption, burn-on-redemption, multi-party payout (Rule F)
- 05-governance.md — emergency dispatch, bicameral upgrade, custody governance
- 06-p2p-settlement.md — sybil collateral, rail hierarchy, custody reconciliation
- 07-wire.md — executor ABI (Rule B + Rule D), key isolation, version discipline
- 08-conformance.md — clause index + test categories
- wire/README.md — placeholder; `.proto` files land Phase 4 onward

## Local commands
None — docs-only tree.

## Owned invariants
- Every `MUST` / `MUST NOT` / `SHALL` clause is a normative behavior gate; adding one is a protocol surface change.
- Clause IDs are stable: `<file-prefix>.<section>` (e.g. `01.9` for Intent ledger). Never renumber a published clause; add new clauses at the end of the file.
- Changes to the invariant index in `00-overview.md` **MUST** mirror the authoritative list in the root `CLAUDE.md`.

## Pitfalls
- Phase 1 is DRAFT. Finalization language (CSL 1.0 preamble, license, canonical hash) lands in Phase 11.
- Spec clauses reference crate symbols by name — renaming a referenced symbol breaks the normative text; grep this tree before refactoring crate-public names.
- `wire/` placeholders stay empty until Phase 4; do not pre-populate `.proto` files here.
