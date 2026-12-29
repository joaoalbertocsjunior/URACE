//! Sprint 181 — economic feedback tests.
//!
//! Verifies that cost savings modulate the mint rate multiplier and that
//! quality score scales the mint yield.

use urace_ledger::{mint_amount_with_quality, CreditLedger};

// ── Savings → mint rate ───────────────────────────────────────────────────────

/// 60% savings → multiplier = 1.0 + clamp(0.60 - 0.30, 0, 0.50) = 1.30
#[test]
fn savings_modulates_mint_rate() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), [0u8; 32]).unwrap();

    // Below floor: no boost.
    ledger.adjust_mint_rate(0.20);
    let m = ledger.mint_rate_multiplier();
    assert!(
        (m - 1.0).abs() < 1e-9,
        "savings below floor should give multiplier 1.0, got {m}"
    );

    // At floor: no boost.
    ledger.adjust_mint_rate(0.30);
    assert!((ledger.mint_rate_multiplier() - 1.0).abs() < 1e-9);

    // 60% savings: delta = 0.30, multiplier = 1.30.
    ledger.adjust_mint_rate(0.60);
    let m = ledger.mint_rate_multiplier();
    assert!(
        (m - 1.30).abs() < 1e-6,
        "60% savings should give multiplier 1.30, got {m}"
    );

    // Capped at 1.50 (savings_pct = 1.0 → delta = 0.50).
    ledger.adjust_mint_rate(1.0);
    let m = ledger.mint_rate_multiplier();
    assert!(
        (m - 1.50).abs() < 1e-6,
        "savings above cap should be clamped to 1.50, got {m}"
    );
}

// ── Quality → yield ───────────────────────────────────────────────────────────

/// score_delta=10, quality_score=150 → multiplier clamped to 2.0 → amount = 20
/// score_delta=10, quality_score=40  → multiplier clamped to 0.5 → amount = 5
#[test]
fn quality_scales_yield() {
    // At ceiling: quality_score=200 → clamp(200/100, 0.5, 2.0) = 2.0 → 10 * 2.0 = 20
    let amount = mint_amount_with_quality(10, 200.0).expect("positive delta must mint");
    assert_eq!(
        amount, 20,
        "quality 200 should double yield to 20, got {amount}"
    );

    // Above ceiling: clamped to 2.0.
    let amount = mint_amount_with_quality(10, 300.0).expect("positive delta must mint");
    assert_eq!(amount, 20, "quality 300 clamped to 2.0x = 20, got {amount}");

    // Low quality: multiplier = clamp(40/100, 0.5, 2.0) = 0.5 → 10 * 0.5 = 5
    let amount = mint_amount_with_quality(10, 40.0).expect("positive delta must mint");
    assert_eq!(
        amount, 5,
        "quality 40 should halve yield to 5, got {amount}"
    );

    // Exactly at floor: multiplier = 0.5.
    let amount = mint_amount_with_quality(10, 50.0).expect("positive delta must mint");
    assert_eq!(amount, 5);

    // Neutral quality: 1.0x.
    let amount = mint_amount_with_quality(10, 100.0).expect("positive delta must mint");
    assert_eq!(amount, 10, "quality 100 = neutral 1.0x = 10, got {amount}");

    // Non-positive delta: no mint.
    assert!(mint_amount_with_quality(0, 100.0).is_none());
    assert!(mint_amount_with_quality(-1, 100.0).is_none());

    // Minimum floor: amount never below 1.
    let amount = mint_amount_with_quality(1, 40.0).expect("positive delta must mint");
    assert!(amount >= 1, "mint amount must be at least 1");
}
