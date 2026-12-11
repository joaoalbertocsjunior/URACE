# Feature Economy

A plain-language guide to how URACE fragments, prices, and distributes capabilities across the P2P network.

---

## 1. What is a feature?

A feature is a **meta-logic descriptor**, not code. It captures:

- An **interface** — the shape of a capability (inputs, outputs, acceptance criteria)
- A **SHA-384 fingerprint** of that interface
- A **lifecycle state** (draft → active → deprecated)
- **Equity positions** — who owns what share, in basis points (1 bp = 0.01%)

What it is *not*: a file, a module, a function, or an implementation. The same feature can be satisfied by different executors at different times. The feature records the _what_; execution records the _how_.

---

## 2. Why fragments?

Without fragmentation, a node holding a feature could give it away for free — ignoring the equity system entirely. Fragments solve the **free-rider problem**:

1. A feature atom is split into **N shards** using Shamir's Secret Sharing (GF(256)).
2. Any **M-of-N** subset is sufficient for reconstruction (threshold = M).
3. Shards are stored across different DHT nodes — no single node holds the full atom.
4. `reconstruct_atom_gated()` requires a valid `ReassemblyKey`, which is only issued by `FeatureEquityLedger::acquire()`.

**Result**: a node holding shards cannot reconstruct the atom unless it has first acquired equity. Attempting reconstruction with a fabricated or zeroed key returns `FragmentError::InvalidKey`. Attempting reconstruction with fewer than M shards returns `FragmentError::ThresholdNotMet`.

**Availability guarantee**: `prove_availability()` produces SHA-384 commitments for each shard without revealing shard content. Any verifier can call `verify_availability()` to confirm all expected shards are present before paying.

---

## 3. How set composition works

A **FeatureSet** is a named, validated grouping of atoms sharing a declared purpose:

- Must be non-empty and contain no duplicate atoms
- Each atom must be `Active` and quality-proven in the catalog
- The set ID is `sha384(sorted_atom_ids | ":" | purpose)` — deterministic regardless of declaration order

**Proportional pricing**: the set's borrow price is the sum of its atoms' borrow prices. Within each atom, payment is split to equity holders by their basis-point weight. No "god atom" can dominate a set's pricing — each atom is weighted equally in the per-atom share.

**Anti-manipulation floor**: if a declared atom price is below 10% of the live market clearing price, it is floored to 90% of market. This blocks colluding owners from artificially deflating a set's apparent cost to undercut honest pricing.

---

## 4. The borrow economy

The flow for a single atom:

1. **Declare price** — atom owner sets `declared_price` in UCR.
2. **Acquire equity** — borrower calls `acquire(atom_id, borrower_id, units)`. Returns a `ReassemblyKey`.
3. **Reconstruct** — borrower calls `reconstruct_atom_gated(shards, &key)`. Succeeds only with a valid key and ≥ threshold shards.
4. **Payment** — `proportional_split(atom_id, amount)` distributes UCR to equity holders by weight.

For a **set**, `borrow_set()` does this atomically across all atoms:
- Acquires equity on each atom in declaration order.
- On any failure, releases all previously acquired atoms in reverse order.
- Returns all `ReassemblyKey`s or `SetBorrowError::AtomBorrowFailed` — never a partial state.

**Equity cap**: a single holder cannot exceed 10,000 bp (100%) in any atom. Attempting to do so returns `EquityError::AntiMonopoly`.

---

## 5. End-to-end flow

```
Declare feature atom
  → Register in FeatureCatalog (Active + quality-proven)
  → fragment_atom(atom_id, data, N, M) → Vec<FeatureFragment>
  → Store each shard in FragmentStore (DHT-backed)
  → prove_availability(shards) → Vec<ShardCommitment>

Consumer wants the atom:
  → verify_availability(commitments, expected_ids)   // confirm shards exist
  → acquire(atom_id, consumer, 100 bp)               // pay borrow price
  → receive ReassemblyKey
  → retrieve_shards_for_atom(atom_id, N) from DHT
  → reconstruct_atom_gated(shards, &key) → Vec<u8>  // actual data

Payment:
  → proportional_split(atom_id, amount)
  → UCR transferred to each equity holder by weight
```

For sets, replace `acquire` with `borrow_set(set, consumer)` for atomic all-or-nothing semantics.

---

## 6. CLI reference

```sh
# Compose a named set from atom IDs
urace features compose --atom atom-a --atom atom-b --purpose "my-use-case"
# Output: set_id, atom_ids, purpose

# Queue a set borrow (requires running daemon)
urace features borrow-set --id <set_id>

# Inspect shard availability for an atom
urace features fragment-status --atom-id <atom_id> --total-shards 5

# Search for atoms by capability tag or feature ID
urace features --query <tag_or_prefix>
```

All commands support `--json` for machine-readable output.

---

## Security properties (adversarially tested)

| Invariant | Test | Location |
|---|---|---|
| Fabricated key rejected | `reconstruct_without_equity_is_rejected` | `tests/feature_economy_adversarial.rs` |
| Below-threshold shard count blocked | `partial_shard_reconstruction_blocked` | `tests/feature_economy_adversarial.rs` |
| Set partial failure rolls back all atoms | `set_borrow_partial_failure_rollbacks_all` | `tests/feature_economy_adversarial.rs` |
| Availability proof spoofing rejected | `availability_proof_spoof_rejected` | `tests/feature_economy_adversarial.rs` |
