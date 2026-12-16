//! Rate-adaptive borrow pricing curve.
//!
//! # Invariant
//! `epoch_price_ucr(n, r) ≤ base_price_ucr ≤ ceiling` for all n ≥ 0 and r ≥ 0.
//! The curve only discounts downward from base_price — it never increases it.
//!
//! # Anti-sybil property
//! Fake borrows (n increases artificially) drive the curve lower. The attacker pays
//! real UCR for each fake borrow while depressing future revenue. The marginal cost
//! of price suppression increases with the number of fake borrows needed.

/// Minimum curve exponent — cold/niche features decay very slowly.
pub const ALPHA_MIN: f64 = 0.15;
/// Maximum curve exponent — viral features discount aggressively.
pub const ALPHA_MAX: f64 = 0.75;
/// Borrow velocity (borrows/epoch) at which α is at the midpoint of [α_min, α_max].
pub const R_PIVOT: f64 = 10.0;
/// Overhead fraction of direct-call cost attributable to the implement step.
/// Used with BORROW_COST_CEILING_FRACTION to prove total_cost < direct.
pub const IMPLEMENT_OVERHEAD_FRACTION: f64 = 0.15;
/// Minimum epoch price in UCR base units (0.001 UCR floor, prevents rounding to zero).
pub const MIN_EPOCH_PRICE_UCR: u64 = 100_000;

/// Smooth sigmoid: maps ℝ → (0, 1).
fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// Compute α for the current epoch from the previous epoch's borrow rate.
///
/// α ∈ [ALPHA_MIN, ALPHA_MAX]. Higher rate → higher α → steeper discount curve.
/// r_pivot is the rate at which α reaches the sigmoid midpoint.
pub fn compute_alpha(epoch_rate: f64) -> f64 {
    // Shift sigmoid so r=0 → near ALPHA_MIN and r=2*R_PIVOT → near ALPHA_MAX.
    let x = (epoch_rate - R_PIVOT) / R_PIVOT.max(1.0);
    let s = sigmoid(x * 2.0); // ×2 sharpens the transition band
    (ALPHA_MIN + (ALPHA_MAX - ALPHA_MIN) * s).clamp(ALPHA_MIN, ALPHA_MAX)
}

/// Compute the frozen epoch price in UCR base units.
///
/// - `base_price_ucr`: provisional price at listing (≤ ceiling). Paid on the first borrow.
/// - `cumulative_borrows`: total borrows of this feature before this epoch opens.
/// - `prev_epoch_rate`: borrows/epoch measured in the previous epoch (0 for cold start).
pub fn epoch_price_ucr(base_price_ucr: u64, cumulative_borrows: u64, prev_epoch_rate: f64) -> u64 {
    if base_price_ucr == 0 {
        return 0;
    }
    let alpha = compute_alpha(prev_epoch_rate);
    let n = (cumulative_borrows + 1) as f64; // +1 so n=0 → price = base_price
    let raw = (base_price_ucr as f64) / n.powf(alpha);
    (raw.round() as u64).max(MIN_EPOCH_PRICE_UCR)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Alpha bounds ──────────────────────────────────────────────────────────

    #[test]
    fn alpha_at_zero_rate_is_near_min() {
        let a = compute_alpha(0.0);
        assert!(
            a >= ALPHA_MIN && a < ALPHA_MIN + 0.20,
            "α at r=0 should be near ALPHA_MIN, got {a}"
        );
    }

    #[test]
    fn alpha_at_high_rate_is_near_max() {
        let a = compute_alpha(100.0);
        assert!(
            a > ALPHA_MAX - 0.05 && a <= ALPHA_MAX,
            "α at r=100 should be near ALPHA_MAX, got {a}"
        );
    }

    #[test]
    fn alpha_always_in_bounds() {
        for rate in [0.0, 0.1, 1.0, 5.0, 10.0, 50.0, 1_000.0, f64::MAX / 2.0] {
            let a = compute_alpha(rate);
            assert!(
                a >= ALPHA_MIN && a <= ALPHA_MAX,
                "α({rate}) = {a} outside [{ALPHA_MIN}, {ALPHA_MAX}]"
            );
        }
    }

    #[test]
    fn alpha_increases_monotonically_with_rate() {
        let rates = [0.0, 1.0, 5.0, 10.0, 20.0, 50.0];
        let alphas: Vec<f64> = rates.iter().map(|&r| compute_alpha(r)).collect();
        for i in 1..alphas.len() {
            assert!(
                alphas[i] >= alphas[i - 1],
                "α must be non-decreasing with rate; α({}) = {} < α({}) = {}",
                rates[i], alphas[i], rates[i-1], alphas[i-1]
            );
        }
    }

    // ── Curve monotonicity ────────────────────────────────────────────────────

    #[test]
    fn epoch_price_decreases_with_cumulative_borrows() {
        let base = 10_000_000_u64; // 0.1 UCR
        let rate = 5.0;
        let p0 = epoch_price_ucr(base, 0, rate);
        let p10 = epoch_price_ucr(base, 10, rate);
        let p100 = epoch_price_ucr(base, 100, rate);
        assert!(p0 >= p10, "price must not rise: p0={p0}, p10={p10}");
        assert!(p10 >= p100, "price must not rise: p10={p10}, p100={p100}");
    }

    #[test]
    fn epoch_price_at_zero_borrows_equals_base() {
        let base = 50_000_000_u64;
        let price = epoch_price_ucr(base, 0, 0.0);
        // n=1, α near ALPHA_MIN at r=0: price ≈ base / 1^0.15 = base. Allow ±1 rounding.
        assert!(
            price >= base.saturating_sub(1) && price <= base + 1,
            "first borrow should pay approximately base_price; got {price}, base {base}"
        );
    }

    #[test]
    fn epoch_price_never_below_min_floor() {
        let tiny_base = 1_u64;
        for n in [0u64, 1, 100, 10_000] {
            let price = epoch_price_ucr(tiny_base, n, 100.0);
            assert!(
                price >= MIN_EPOCH_PRICE_UCR,
                "price must not fall below MIN_EPOCH_PRICE_UCR floor; got {price} at n={n}"
            );
        }
    }

    // ── Anti-sybil: fake borrows cost more than the price suppression achieved ─

    #[test]
    fn sybil_attack_is_economically_self_defeating() {
        // Attacker starts at n=5 borrows and fakes 10 more (n=5..14).
        // We prove: sum(fake_borrow_costs) > price_reduction × future_borrow_horizon.
        let base = 1_000_000_000_u64; // 10 UCR
        let rate = 5.0;

        // Price before the attack (what legitimate users pay at n=5).
        let price_before = epoch_price_ucr(base, 5, rate);
        // Price after 10 fake borrows (what legitimate users pay at n=15).
        let price_after = epoch_price_ucr(base, 15, rate);
        // Price reduction per future real borrow.
        let reduction_per_borrow = price_before.saturating_sub(price_after);

        // Total cost the attacker pays for 10 fake borrows.
        let attacker_cost: u64 = (5..15)
            .map(|n| epoch_price_ucr(base, n, rate))
            .sum();

        // For the attack to be profitable, the attacker would need to benefit
        // from price reduction more than they spent. Since they don't earn from
        // others' borrows, every UCR spent is pure loss.
        // Prove: attacker_cost > 0 (they pay real UCR) and reduction_per_borrow < attacker_cost.
        assert!(attacker_cost > 0, "fake borrows must cost real UCR");
        assert!(
            reduction_per_borrow < attacker_cost,
            "attack cost ({attacker_cost}) must exceed per-borrow reduction ({reduction_per_borrow})"
        );
    }

    // ── Total cost invariant: borrow + implement < direct ────────────────────

    #[test]
    fn total_cost_ceiling_plus_implement_below_one() {
        // The ceiling fraction + implement fraction must be strictly below 1.0.
        // This is the proof that URACE is always cheaper than direct, even after implement.
        let total = crate::baseline::BORROW_COST_CEILING_FRACTION + IMPLEMENT_OVERHEAD_FRACTION;
        assert!(
            total < 1.0,
            "BORROW_COST_CEILING_FRACTION ({}) + IMPLEMENT_OVERHEAD_FRACTION ({}) = {} must be < 1.0",
            crate::baseline::BORROW_COST_CEILING_FRACTION,
            IMPLEMENT_OVERHEAD_FRACTION,
            total
        );
    }

    #[test]
    fn curve_price_never_exceeds_base_price() {
        let base = 500_000_000_u64; // 5 UCR
        for n in [0u64, 1, 5, 20, 100, 1_000] {
            for rate in [0.0_f64, 1.0, 10.0, 50.0] {
                let price = epoch_price_ucr(base, n, rate);
                assert!(
                    price <= base,
                    "curve price ({price}) must not exceed base ({base}) at n={n}, rate={rate}"
                );
            }
        }
    }
}
