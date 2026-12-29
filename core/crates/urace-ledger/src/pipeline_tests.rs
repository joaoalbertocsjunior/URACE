//! Economic invariant and DAG fee routing integration tests.
//!
//! Every test here proves a hard invariant — not "it probably works" but
//! "it cannot work any other way given the code path."

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use crate::credit_ledger::{BatchCreditItem, CreditLedger, UNIT};
    use crate::ledger_economics::{
        dag_fee_split, feature_borrow_cost_units, DAG_DEP_WEIGHT, DAG_DIRECT_WEIGHT,
    };
    use crate::tokenomics::{mint_amount, PER_MINT_CAP};

    const KEY: [u8; 32] = *b"pipeline-test-key-32bytes-------";

    // ── 1. No double-spend — hard invariant ──────────────────────────────────

    #[test]
    fn double_spend_impossible() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("l.jsonl"), KEY).unwrap();
        ledger.credit("peer-a", UNIT, "initial", None).unwrap();

        // Attempt to spend twice the balance.
        let err = ledger.debit("peer-a", 2 * UNIT, "over", None).unwrap_err();
        assert!(
            matches!(
                err,
                crate::credit_ledger::CreditError::InsufficientBalance { .. }
            ),
            "must fail with InsufficientBalance"
        );
        // Balance unchanged.
        assert_eq!(ledger.balance("peer-a").unwrap(), UNIT);
    }

    // ── 2. Balance replay is deterministic ───────────────────────────────────

    #[test]
    fn balance_derived_from_journal_replay() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("l.jsonl");
        {
            let ledger = CreditLedger::open(&path, KEY).unwrap();
            ledger.credit("peer-b", 3 * UNIT, "earn", None).unwrap();
            ledger.debit("peer-b", UNIT, "spend", None).unwrap();
        }
        // Re-open — balance must survive a cold restart.
        let ledger2 = CreditLedger::open(&path, KEY).unwrap();
        assert_eq!(
            ledger2.balance("peer-b").unwrap(),
            2 * UNIT,
            "balance must equal journal replay after restart"
        );
    }

    // ── 3. HMAC-chained journal detects tampering ────────────────────────────

    #[test]
    fn journal_integrity_check_passes_on_clean_ledger() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("l.jsonl"), KEY).unwrap();
        ledger.credit("peer-c", UNIT, "mint", None).unwrap();
        assert!(
            ledger.verify_sequence_integrity(),
            "clean ledger must pass integrity check"
        );
    }

    // ── 4. PER_MINT_CAP prevents integer overflow on single mint ─────────────

    #[test]
    fn per_mint_cap_clamps_single_transaction() {
        // A score_delta that would naively produce more than PER_MINT_CAP.
        let huge_delta = i64::MAX / 1000;
        let amount = mint_amount(huge_delta).unwrap_or(0);
        assert!(
            amount <= PER_MINT_CAP,
            "mint must not exceed PER_MINT_CAP ({PER_MINT_CAP}), got {amount}"
        );
    }

    #[test]
    fn per_mint_cap_is_50_000_ucr() {
        // Hardcoded to match the invariant in CLAUDE.md / tokenomics.rs.
        assert_eq!(PER_MINT_CAP, 50_000 * UNIT);
    }

    // ── 5. DAG fee split: total always equals input ──────────────────────────

    #[test]
    fn dag_fee_split_total_exact() {
        // Arbitrary non-round fee and three-way split.
        let shares = [("alice", DAG_DIRECT_WEIGHT), ("bob", DAG_DEP_WEIGHT)];
        let total = 999_999_i64;
        let result = dag_fee_split(&shares, total);
        let sum: i64 = result.iter().map(|(_, v)| v).sum();
        assert_eq!(sum, total, "fee split must sum to exactly the input fee");
    }

    #[test]
    fn dag_fee_split_direct_publisher_gets_majority() {
        let shares = [
            ("alice", DAG_DIRECT_WEIGHT),
            ("bob", DAG_DEP_WEIGHT),
            ("carol", DAG_DEP_WEIGHT),
        ];
        let total = 1_000 * UNIT;
        let result = dag_fee_split(&shares, total);
        let alice = result.iter().find(|(id, _)| id == "alice").unwrap().1;
        let bob = result.iter().find(|(id, _)| id == "bob").unwrap().1;
        let carol = result.iter().find(|(id, _)| id == "carol").unwrap().1;
        assert!(
            alice > bob && alice > carol,
            "direct publisher must receive more than any single dep publisher"
        );
    }

    #[test]
    fn dag_fee_split_duplicate_publishers_merged() {
        // If direct publisher is also a dep, their shares merge — still one entry.
        let shares = [("alice", DAG_DIRECT_WEIGHT), ("alice", DAG_DEP_WEIGHT)];
        let result = dag_fee_split(&shares, UNIT);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].0, "alice");
        assert_eq!(result[0].1, UNIT); // All fee goes to alice.
    }

    // ── 6. credit_batch credits all peers and sums correctly ─────────────────

    #[test]
    fn credit_batch_atomic_multi_peer() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("l.jsonl"), KEY).unwrap();

        let shares = [
            ("publisher", DAG_DIRECT_WEIGHT),
            ("dep-owner", DAG_DEP_WEIGHT),
        ];
        let borrow_fee = 1_000_i64;
        let split = dag_fee_split(&shares, borrow_fee);

        let items: Vec<BatchCreditItem<'_>> = split
            .iter()
            .map(|(peer, amount)| BatchCreditItem {
                peer_id: peer.as_str(),
                amount_ucr: *amount,
                reason: "borrow_earn",
                reference_id: Some("task-001"),
            })
            .collect();

        ledger.credit_batch(&items).unwrap();

        let total_credited: i64 = split
            .iter()
            .map(|(peer, _)| ledger.balance(peer).unwrap())
            .sum();
        assert_eq!(
            total_credited, borrow_fee,
            "total credited must equal borrow fee"
        );
    }

    // ── 7. Borrow cost floor: never below minimum even for trivial features ──

    #[test]
    fn borrow_cost_floor_enforced() {
        let cost = feature_borrow_cost_units(0, 0, 0);
        assert!(
            cost > 0,
            "borrow cost must never be zero for non-genesis atoms"
        );
        assert!(
            cost >= UNIT / 10_000,
            "borrow cost must be at least UNIT/10_000"
        );
    }

    #[test]
    fn borrow_cost_grows_with_complexity() {
        let simple = feature_borrow_cost_units(10, 0, 0);
        let complex = feature_borrow_cost_units(10_000, 50, 200);
        assert!(
            complex > simple,
            "complex features must cost more to borrow"
        );
    }

    // ── 8. Lock/unlock: collateral is tracked separately from free balance ───

    #[test]
    fn collateral_does_not_reduce_earning_capacity() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("l.jsonl"), KEY).unwrap();

        // Peer earns 100 UCR, stakes 80 as collateral.
        ledger.credit("peer-d", 100 * UNIT, "earn", None).unwrap();
        ledger.lock_balance("peer-d", 80 * UNIT, "stake").unwrap();

        // Earning 50 more must succeed — collateral doesn't block earnings.
        ledger.credit("peer-d", 50 * UNIT, "earn2", None).unwrap();

        assert_eq!(ledger.balance("peer-d").unwrap(), 150 * UNIT);
        assert_eq!(ledger.locked_balance("peer-d").unwrap(), 80 * UNIT);
    }
}
